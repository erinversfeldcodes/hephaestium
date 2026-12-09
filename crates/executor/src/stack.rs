//! A repository's stack, started to prove a change by using it.
//!
//! The manifest says how a stack is started, reached and stopped, what it needs, and one journey
//! through it that leaves evidence. A run starts it, waits for it to be reached, runs the
//! journey, keeps the evidence the journey left (each file's name, size and hash), and stops it,
//! whatever happened, so that nothing is left running. It is a gate called `stack`: it is judged
//! with the others, and its report says what was started, reached, driven and stopped.
//!
//! Every command is bounded by the time the manifest gives it and by what the run has left, runs
//! in the workspace under the repository's toolchain, and has the environment a gate has, with
//! the variables the stack declares it needs and no setting of the worker's own. Evidence the
//! journey leaves in the workspace is the repository's to keep out of the change (it belongs in
//! `.gitignore`). A stack the machine cannot run (a service it does not provide, a variable
//! that is not set) is not started, and the gate is skipped and says why.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use globset::{GlobBuilder, GlobSetBuilder};
use heph::gate::{self, GateResult};
use heph::manifest::{Manifest, Stack};
use heph::process::{Ended, Go, Tail, Tick, execute_with_tail};
use serde_json::{Value, json};

/// The name the gate has in the events and the record.
pub const GATE: &str = "stack";

/// The most evidence files kept, and the largest one hashed.
const MOST_FILES: usize = 200;
const LARGEST_HASHED: u64 = 25 * 1024 * 1024;

/// How long one check that the stack can be reached may take, and how long to wait between them.
const READY_CHECK: Duration = Duration::from_secs(15);
const READY_EVERY: Duration = Duration::from_secs(1);

/// The variable that says which services this machine provides, as a comma-separated list.
pub const SERVICES_VARIABLE: &str = "HEPH_STACK_SERVICES";

/// How the stack came out.
pub struct Ran {
    pub result: GateResult,
    /// What went wrong, when something did; the result is a failure exactly then.
    pub failure: Option<String>,
}

/// The services this machine provides.
#[must_use]
pub fn provided() -> Vec<String> {
    std::env::var(SERVICES_VARIABLE)
        .unwrap_or_default()
        .split(',')
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty())
        .collect()
}

/// What a stack is started with: what to run, where, what it may be given, what the machine
/// provides, how long is left, and where its output goes.
pub struct Launch<'a, L> {
    pub manifest: &'a Manifest,
    pub stack: &'a Stack,
    pub workspace: &'a Path,
    /// The value of a variable, for what the stack declares it needs and for wrapping a command.
    pub lookup: L,
    /// The services this machine provides.
    pub services: &'a [String],
    /// When the run's own time is up: no command is given longer than is left.
    pub deadline: Option<Instant>,
    pub printed: &'a Tail,
}

/// Start the stack, reach it, run the journey, keep its evidence and stop the stack. `tick` is
/// the run's heartbeat while it waits.
pub fn run(launch: Launch<'_, impl Fn(&str) -> Option<String>>, mut tick: Tick<'_>) -> Ran {
    let Launch {
        manifest,
        stack,
        workspace,
        lookup,
        services,
        deadline,
        printed,
    } = launch;
    let began = Instant::now();
    let wrap = |command: &[String]| gate::wrap(manifest, command, &lookup);
    let start = wrap(&stack.start);

    if let Some(reason) = cannot_run(stack, services, &lookup) {
        return left_unrun(start, reason);
    }
    // What the stack declares it needs is given to it by name, and to nothing else of the run.
    let environment: Vec<(String, String)> = stack
        .requires
        .keys()
        .filter_map(|variable| lookup(variable).map(|value| (variable.clone(), value)))
        .collect();

    let mut report = Report::default();
    let mut failure: Option<String> = None;

    let started = phase(
        &start,
        workspace,
        within(stack.timeout_seconds, deadline),
        &environment,
        printed,
        &mut tick,
    );
    report.started = matches!(started, Ended::Exited(0));
    if report.started {
        report.reached = reach(
            &wrap(&stack.ready),
            workspace,
            within(stack.ready_timeout_seconds, deadline),
            &environment,
            printed,
            &mut tick,
        );
        if report.reached {
            let journey = phase(
                &wrap(&stack.journey.run),
                workspace,
                within(stack.journey.timeout_seconds, deadline),
                &environment,
                printed,
                &mut tick,
            );
            report.journey = Some(journey);
            match evidence(workspace, &stack.journey.evidence) {
                Ok(kept) => report.evidence = kept,
                Err(reason) => failure = Some(reason),
            }
            if !matches!(journey, Ended::Exited(0)) {
                failure = Some(format!("the journey {}", how(journey)));
            }
        } else {
            failure = Some(format!(
                "the stack was not reached within {} seconds",
                stack.ready_timeout_seconds
            ));
        }
    } else {
        failure = Some(format!(
            "the stack could not be started: it {}",
            how(started)
        ));
    }

    let stopped = stop(
        &wrap(&stack.stop),
        (stack, workspace, &environment),
        printed,
        tick.every,
    );
    report.stopped = matches!(stopped, Ended::Exited(0));
    if !report.stopped {
        let said = format!("the stack could not be stopped: it {}", how(stopped));
        failure = Some(failure.map_or(said.clone(), |earlier| format!("{earlier}; {said}")));
    }

    let milliseconds = u64::try_from(began.elapsed().as_millis()).unwrap_or(u64::MAX);
    let mut result = gate::reported(
        GATE,
        failure.is_some(),
        start,
        milliseconds,
        report.to_json(failure.as_deref()),
    );
    if let Some(Ended::TimedOut) = report.journey.filter(|j| matches!(j, Ended::TimedOut)) {
        result.exit_code = None;
    }
    Ran { result, failure }
}

/// Whatever happened, and even when the run was told to stop, the stack is stopped. A command is
/// not started while the run is cancelled, so the flag is put down for the stop and put back
/// after it, and the stop's own heartbeat does not end it.
fn stop(
    command: &[String],
    (stack, workspace, environment): (&Stack, &Path, &[(String, String)]),
    printed: &Tail,
    every: Duration,
) -> Ended {
    let _flag = CancellationPutDown::new();
    let mut carry_on = || Go::On;
    phase(
        command,
        workspace,
        within(stack.timeout_seconds, None),
        environment,
        printed,
        &mut Tick {
            every,
            call: &mut carry_on,
        },
    )
}

/// The run's cancellation flag, put down while it is held and put back as it was when it is
/// dropped, so that a panic while the stack is stopped does not leave a cancelled run looking
/// as if it was never told to stop.
struct CancellationPutDown {
    was_cancelled: bool,
}

impl CancellationPutDown {
    fn new() -> Self {
        let was_cancelled = heph::process::cancelled();
        heph::process::reset_cancellation();
        Self { was_cancelled }
    }
}

impl Drop for CancellationPutDown {
    fn drop(&mut self) {
        if self.was_cancelled {
            heph::process::cancel();
        }
    }
}

/// Why the machine cannot run the stack, when it cannot: a service it does not provide, or a
/// variable that is not set. What it cannot give is not asked of it.
fn cannot_run(
    stack: &Stack,
    services: &[String],
    lookup: &impl Fn(&str) -> Option<String>,
) -> Option<String> {
    let lacking: Vec<&str> = stack
        .services
        .iter()
        .map(String::as_str)
        .filter(|service| !services.iter().any(|provided| provided == service))
        .collect();
    if !lacking.is_empty() {
        let has = if services.is_empty() {
            "none".to_owned()
        } else {
            services.join(", ")
        };
        return Some(format!(
            "this machine does not provide {} (it provides {has})",
            lacking.join(", ")
        ));
    }
    let missing: Vec<&str> = stack
        .requires
        .keys()
        .map(String::as_str)
        .filter(|variable| lookup(variable).is_none_or(|value| value.is_empty()))
        .collect();
    (!missing.is_empty()).then(|| format!("what it needs is not set: {}", missing.join(", ")))
}

/// A result for a stack that was not started, and why.
fn left_unrun(command: Vec<String>, reason: String) -> Ran {
    Ran {
        result: gate::skipped_because(GATE, command, reason),
        failure: None,
    }
}

#[derive(Default)]
struct Report {
    started: bool,
    reached: bool,
    journey: Option<Ended>,
    stopped: bool,
    evidence: Vec<Value>,
}

impl Report {
    fn to_json(&self, failure: Option<&str>) -> Value {
        json!({
            "started": self.started,
            "reached": self.reached,
            "journey": self.journey.map(|ended| match ended {
                Ended::Exited(0) => "passed",
                Ended::TimedOut => "timed_out",
                _ => "failed",
            }),
            "stopped": self.stopped,
            "evidence": self.evidence,
            "failure": failure,
        })
    }
}

/// How a command ended, in words that finish "it ...".
fn how(ended: Ended) -> String {
    match ended {
        Ended::Exited(code) => format!("exited with {code}"),
        Ended::TimedOut => "ran out of time".to_owned(),
        Ended::NotRun(_) => "could not be run".to_owned(),
        Ended::Cancelled => "was cancelled".to_owned(),
    }
}

/// How long a command may run: what the manifest gives it, and no longer than the run has left.
fn within(declared: u64, deadline: Option<Instant>) -> Duration {
    let declared = Duration::from_secs(declared);
    deadline.map_or(declared, |deadline| {
        declared.min(deadline.saturating_duration_since(Instant::now()))
    })
}

fn phase(
    command: &[String],
    workspace: &Path,
    timeout: Duration,
    environment: &[(String, String)],
    printed: &Tail,
    tick: &mut Tick<'_>,
) -> Ended {
    execute_with_tail(
        command,
        workspace,
        timeout,
        false,
        environment,
        crate::run::say,
        Some(printed),
        Some(tick.reborrow()),
    )
    .map_or(Ended::NotRun(127), |(ended, _)| ended)
}

/// Ask whether the stack can be reached, again and again, until it can or the time is up.
fn reach(
    ready: &[String],
    workspace: &Path,
    allowed: Duration,
    environment: &[(String, String)],
    printed: &Tail,
    tick: &mut Tick<'_>,
) -> bool {
    let until = heph::process::after(allowed);
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() || heph::process::cancelled() {
            return false;
        }
        let asked = phase(
            ready,
            workspace,
            READY_CHECK.min(left),
            environment,
            printed,
            tick,
        );
        if matches!(asked, Ended::Exited(0)) {
            return true;
        }
        if matches!(asked, Ended::Cancelled) {
            return false;
        }
        std::thread::sleep(READY_EVERY.min(until.saturating_duration_since(Instant::now())));
    }
}

/// The files the journey left that the manifest says are its evidence: each one's name, size and
/// hash, in name order, at most [`MOST_FILES`] of them.
///
/// # Errors
///
/// A pattern that is not one is why: no evidence is not what a journey with a broken pattern is
/// taken to have left, so the stack fails and says which.
fn evidence(workspace: &Path, patterns: &[String]) -> Result<Vec<Value>, String> {
    let mut builder = GlobSetBuilder::new();
    for pattern in patterns {
        let glob = GlobBuilder::new(pattern)
            .literal_separator(true)
            .build()
            .map_err(|e| format!("the evidence pattern {pattern} is not valid: {e}"))?;
        builder.add(glob);
    }
    let set = builder
        .build()
        .map_err(|e| format!("the evidence patterns are not valid: {e}"))?;
    let mut found = BTreeSet::new();
    walk(workspace, workspace, &set, &mut found);
    Ok(found
        .into_iter()
        .take(MOST_FILES)
        .filter_map(|relative| {
            let path = workspace.join(&relative);
            let bytes = std::fs::metadata(&path).ok()?.len();
            let sha256 = if bytes <= LARGEST_HASHED {
                std::fs::read(&path)
                    .map(|content| crate::stream::sha256_hex(&content))
                    .unwrap_or_default()
            } else {
                String::new()
            };
            Some(json!({"path": relative, "bytes": bytes, "sha256": sha256}))
        })
        .collect())
}

fn walk(root: &Path, directory: &Path, set: &globset::GlobSet, found: &mut BTreeSet<String>) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path: PathBuf = entry.path();
        let name = entry.file_name();
        if name == ".git" || name == "node_modules" {
            continue;
        }
        // A link is not followed: evidence is what the journey wrote inside the workspace.
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            walk(root, &path, set, found);
        } else if kind.is_file()
            && let Ok(relative) = path.strip_prefix(root)
        {
            let relative = relative.to_string_lossy().replace('\\', "/");
            if set.is_match(&relative) && found.len() < MOST_FILES * 4 {
                found.insert(relative);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{CancellationPutDown, within};

    #[test]
    fn a_command_is_given_what_the_manifest_says_and_no_longer_than_the_run_has_left() {
        assert_eq!(within(5, None), Duration::from_secs(5));
        assert_eq!(
            within(5, Some(Instant::now() + Duration::from_secs(600))),
            Duration::from_secs(5)
        );
        assert!(
            within(600, Some(Instant::now() + Duration::from_secs(1))) <= Duration::from_secs(1)
        );
        assert_eq!(
            within(5, Instant::now().checked_sub(Duration::from_secs(1))),
            Duration::ZERO,
            "a run with no time left gives none"
        );
    }

    #[test]
    fn a_panic_while_the_flag_is_down_puts_it_back() {
        heph::process::cancel();
        let panicked = std::panic::catch_unwind(|| {
            let _down = CancellationPutDown::new();
            assert!(!heph::process::cancelled(), "put down while held");
            panic!("the stop went wrong");
        });
        let back = heph::process::cancelled();
        heph::process::reset_cancellation();
        assert!(panicked.is_err());
        assert!(back, "the cancellation was lost by the panic");
    }
}
