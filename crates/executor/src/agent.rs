//! Running the agent: start it through its adapter, relay what it says as it
//! says it, and stop it, and everything it started, at the workload's limits.

use std::cell::{Cell, RefCell};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use contracts::v1alpha1::agent_runtime::Kind as AgentRuntimeKind;
use contracts::v1alpha1::event::Kind;
use contracts::v1alpha1::finished::Outcome;
use contracts::v1alpha1::skill_loaded;
use contracts::v1alpha1::{Cost, Heartbeat, LaunchPlan, Load, SkillLoaded, Workload};
use heph::process::{Go, Streamed, Tick, stream_with_input};

use crate::adapter::Adapter;
use crate::run::{Refused, say};
use crate::secrets::Secrets;
use crate::stream::{Phase, Stream};
use crate::tool::Tool;

/// How the agent's part of the run ended.
pub enum End {
    /// It exited cleanly, within its limits.
    Done,
    /// It did not finish its work, and why.
    Failed(String),
    /// It ran past the workload's timeout.
    TimedOut(String),
    /// The executor was told to stop, and the agent was stopped with everything it
    /// started.
    Cancelled,
}

impl End {
    /// How the run ends on this: a clean end is a completed one, and being told to stop is a
    /// failure with nothing to say.
    #[must_use]
    pub fn into_outcome(self) -> (Outcome, String) {
        match self {
            Self::Done => (Outcome::Completed, String::new()),
            Self::Failed(reason) => (Outcome::Failed, reason),
            Self::TimedOut(reason) => (Outcome::TimedOut, reason),
            Self::Cancelled => (Outcome::Failed, String::new()),
        }
    }

    /// How the run ends on this, or nothing when the agent finished cleanly and the run goes on.
    #[must_use]
    pub fn stops_the_run(self) -> Option<(Outcome, String)> {
        match self {
            Self::Done => None,
            stopped => Some(stopped.into_outcome()),
        }
    }
}

/// Where the agent asks how long is left: a script beside the workspace, so that it is not part
/// of the repository. It is written for every agent, so that no adapter has to tell time.
#[must_use]
pub fn clock_path(workspace: &Path) -> PathBuf {
    heph::layout::beside(workspace, "time-left")
}

/// The script that says how long is left, and, once half and then three quarters of the time
/// have gone, says so. `TIME_LEFT_NOW` replaces the instant it is asked, so that a test can ask at
/// fixed instants without waiting. It works the answer out when it is run, from the instants the run
/// starts and must end, so it is right whenever it is asked and needs no process of its own.
fn clock_script(started: u64, ends: u64) -> String {
    format!(
        r#"#!/bin/sh
started={started}
ends={ends}
now=${{TIME_LEFT_NOW:-$(date +%s)}}
total=$((ends - started))
elapsed=$((now - started))
left=$((ends - now))
if [ "$left" -le 0 ]; then
  echo "Your time is up."
  exit 0
fi
echo "$(( (left + 59) / 60 )) minute(s) left of $(( (total + 59) / 60 )) minute(s), and the run ends at $(date -u -r "$ends" '+%H:%M UTC' 2>/dev/null || date -u -d "@$ends" '+%H:%M UTC')."
if [ $((elapsed * 4)) -ge $((total * 3)) ]; then
  echo "Three quarters of your time have gone. Stop verifying now: do not start another suite or wait on anything. Deliver what you have, write the commit message, description and resolution, and say in the description what you did not run."
elif [ $((elapsed * 2)) -ge "$total" ]; then
  echo "Half of your time has gone."
fi
"#
    )
}

/// The instant, in seconds since the epoch, at which the clock the agent asks says the run ends.
/// The prompt reads it from the script, so the end it states and the end the script gives are one
/// instant and not two read a moment apart.
#[must_use]
pub fn clock_end(workspace: &Path) -> Option<u64> {
    let script = std::fs::read_to_string(clock_path(workspace)).ok()?;
    script
        .lines()
        .find_map(|line| line.strip_prefix("ends="))
        .and_then(|value| value.parse().ok())
}

/// Write the clock the agent asks, for a run that has `timeout` from now.
fn write_clock(workspace: &Path, timeout: Duration) -> std::io::Result<()> {
    let started = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    std::fs::write(
        clock_path(workspace),
        clock_script(started, started + timeout.as_secs()),
    )
}

/// The script an agent runs a command under artificial load with, beside the workspace: the
/// bounded helper, with the ledger it notes each load in.
#[must_use]
pub fn load_path(workspace: &Path) -> PathBuf {
    sibling(workspace, "load")
}

/// Where each load is noted, one JSON object a line.
#[must_use]
fn load_ledger_path(workspace: &Path) -> PathBuf {
    sibling(workspace, "load.jsonl")
}

fn sibling(workspace: &Path, extension: &str) -> PathBuf {
    heph::layout::beside(workspace, extension)
}

/// Write the helper script. It runs this very executor as `load`, so it needs nothing else to
/// be installed, and it notes in the run's own ledger.
fn write_load_helper(workspace: &Path) -> std::io::Result<()> {
    let program = std::env::current_exe()?;
    let script = format!(
        "#!/bin/sh\nHEPH_LOAD_LEDGER='{ledger}' exec '{program}' load -- \"$@\"\n",
        ledger = load_ledger_path(workspace).display(),
        program = program.display()
    );
    let path = load_path(workspace);
    std::fs::write(&path, script)?;
    std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o755))
}

/// Write the helper an agent runs a named observation of a live system with, when a person allowed
/// any for this repository and this machine defines them.
fn write_observe_helper(workload: &Workload, workspace: &Path) -> std::io::Result<()> {
    let file = std::env::var_os(crate::observe::FILE_VARIABLE).map(std::path::PathBuf::from);
    write_observe_helper_with(workload, workspace, file.as_deref(), std::env::current_exe)
}

/// As `write_observe_helper`, for this file and this way of finding the executor. The executor is
/// looked for only when there is something to write, so that a machine that cannot say where the
/// executor is does not fail a run that was allowed no observation.
fn write_observe_helper_with(
    workload: &Workload,
    workspace: &Path,
    file: Option<&Path>,
    program: impl FnOnce() -> std::io::Result<PathBuf>,
) -> std::io::Result<()> {
    let allowed = workload
        .reach
        .as_ref()
        .map_or(&[][..], |reach| &reach.observe[..]);
    if allowed.is_empty() || file.is_none() {
        return Ok(());
    }
    crate::observe::write_helper(&program()?, workspace, allowed, file)
}

/// The loads the run made, as the helper noted them.
#[must_use]
pub fn loads_of(workspace: &Path) -> Vec<Load> {
    heph::load::notes(&load_ledger_path(workspace))
        .into_iter()
        .map(|note| Load {
            command: note.command,
            loops: i32::try_from(note.loops).unwrap_or(i32::MAX),
            seconds: note.seconds,
            load_before: note.load_before.unwrap_or(0.0),
            load_after: note.load_after.unwrap_or(0.0),
            refused: note.refused.unwrap_or_default(),
        })
        .collect()
}

/// The environment the agent has: the secrets its adapter names, and for an evaluation
/// the read-only token.
fn environment_for(
    names: &[String],
    workload: &Workload,
    secrets: &Secrets,
) -> Vec<(String, String)> {
    let mut environment: Vec<(String, String)> = names
        .iter()
        .filter_map(|name| {
            secrets
                .get(name)
                .map(str::to_owned)
                .or_else(|| std::env::var(name).ok())
                .map(|value| (name.clone(), value))
        })
        .collect();
    // An evaluation reads runs, caches, pull requests and issues, and a step of the questioning
    // reads a ticket's thread, so those alone are given the read-only token, under the name `gh` looks for. It is the executor and not the
    // adapter that decides, so no adapter's plan can hand it to another kind of workload,
    // and the token that writes is never part of it.
    if (workload.completeness.is_some() || workload.gap.is_some())
        && let Some(token) = secrets.get(crate::secrets::READ_TOKEN)
    {
        environment.push(("GH_TOKEN".to_owned(), token.to_owned()));
    }
    environment
}

/// Run the agent in the workspace.
///
/// It holds only the environment variables its plan names, and only those the
/// executor has. The workload's timeout bounds it. The budget is what it reports
/// spending in the budget's own unit, never converted from another: once it is
/// passed the agent is stopped. `spent` is what the workload has spent so far, in
/// that unit, and is added to as this agent reports: a run that asks an agent twice
/// spends from one budget, not from two. A heartbeat is written every `heartbeat`
/// while it runs.
///
/// # Errors
///
/// Returns the error if an event could not be written.
///
/// # Panics
///
/// If the workload has no timeout or budget. Reading a workload refuses one
/// without them, so reaching here without them is a defect in the caller.
pub fn run<W: Write>(
    adapter: &dyn Adapter,
    workload: &Workload,
    workspace: &Path,
    heartbeat: Duration,
    secrets: &Secrets,
    spent: &Cell<f64>,
    stream_out: &mut Stream<'_, W>,
) -> Result<End, Refused> {
    // Every agent passes through here, so this is the one place its time is counted: a reader
    // is told from the agent that makes the change by the workload it was given.
    let phase = if workload.review.is_some() {
        Phase::Review
    } else {
        Phase::Agent
    };
    let began = Instant::now();
    let ended = run_untimed(
        adapter, workload, workspace, heartbeat, secrets, spent, stream_out,
    );
    stream_out.add_time(phase, began);
    ended
}

/// What a call outside the run's stream came to: what it said, what it spent and what answered.
pub type Answered = (String, Vec<Cost>, Vec<String>);

/// Make one call of the runtime for its answer alone: what it says and what it cost, with
/// nothing written to any stream. `tick` is called while it is waited for.
///
/// # Errors
///
/// Returns why the call gave no answer.
pub fn answer(
    adapter: &dyn Adapter,
    workload: &Workload,
    plan: &LaunchPlan,
    secrets: &Secrets,
    tick: &mut Tick<'_>,
) -> Result<Answered, String> {
    let timeout = workload
        .limits
        .as_ref()
        .and_then(|limits| limits.timeout.as_ref())
        .map_or(Duration::ZERO, |t| {
            Duration::from_secs(u64::try_from(t.seconds).unwrap_or(0))
        });
    let mut environment = environment_for(&plan.env_names, workload, secrets);
    environment.extend(crate::toolenv::environment(
        workload,
        Path::new(&plan.working_directory),
        |name| std::env::var(name).ok(),
    ));
    let mut said = String::new();
    let mut costs = Vec::new();
    let mut models: Vec<String> = Vec::new();
    let ended = heph::container::contained(|| {
        stream_with_input(
            &contained(plan, &environment),
            Path::new(&plan.working_directory),
            &environment,
            &plan.stdin,
            timeout,
            tick.every,
            |line| {
                for kind in adapter.translate(line).unwrap_or_default() {
                    match kind {
                        Kind::AgentMessage(message) => said = message.text,
                        Kind::Cost(cost) => costs.push(cost),
                        Kind::ModelAnswered(answered) if !models.contains(&answered.model) => {
                            models.push(answered.model);
                        }
                        _ => {}
                    }
                }
                Go::On
            },
            || (tick.call)(),
            say,
        )
    })
    .map_err(|error| error.to_string())?;
    match ended {
        Streamed::Exited(0) => Ok((said, costs, models)),
        Streamed::Exited(code) => Err(format!("the call exited with code {code}")),
        Streamed::TimedOut => Err("the call timed out".to_owned()),
        _ => Err("the call did not end by itself".to_owned()),
    }
}

fn over_budget(spent: f64, budget: f64) -> String {
    format!("the agent spent {spent} against a budget of {budget}, and was stopped")
}

/// Say what the agent is left able to load, before it starts, so that a run records what it had
/// and not only what it used.
fn say_offered_skills<W: Write>(
    adapter: &dyn Adapter,
    workload: &Workload,
    workspace: &Path,
    stream: &mut Stream<'_, W>,
) -> std::io::Result<()> {
    for skill in adapter
        .offered_skills(workspace)
        .into_iter()
        .chain(given_skills(workload))
    {
        stream.emit(Kind::SkillLoaded(skill))?;
    }
    Ok(())
}

/// The skills whose text the workload puts in the agent's prompt, each with the hash of that
/// text: what a judgement and a step of the questioning follow.
#[must_use]
pub fn given_skills(workload: &Workload) -> Vec<SkillLoaded> {
    let given = [
        (
            "ticket-completeness",
            workload.completeness.as_ref().map(|c| &c.skill_document),
        ),
        (
            "close-the-gap",
            workload.gap.as_ref().map(|g| &g.skill_document),
        ),
    ];
    given
        .into_iter()
        .filter_map(|(name, text)| Some((name, text?)))
        .map(|(name, text)| SkillLoaded {
            name: name.to_owned(),
            path: format!(".athenaeum/skills/{name}/SKILL.md"),
            sha256: crate::stream::sha256_hex(text.as_bytes()),
            r#use: skill_loaded::Use::Given as i32,
        })
        .collect()
}

/// The command that starts the agent, in the run's container when it has one.
fn contained(plan: &LaunchPlan, environment: &[(String, String)]) -> Vec<String> {
    contained_named(plan, environment).0
}

/// As [`contained`], and the name of the container, which is none when the run has none.
fn contained_named(
    plan: &LaunchPlan,
    environment: &[(String, String)],
) -> (Vec<String>, Option<String>) {
    heph::container::wrap_named(
        &plan.command,
        Path::new(&plan.working_directory),
        environment,
    )
}

/// What a line of the agent's output says that is not an event: the session it is, a usage limit
/// that refused it and the size of its context.
fn note_line<W: Write>(adapter: &dyn Adapter, line: &str, stream: &mut Stream<'_, W>) {
    if let Some(id) = adapter.session(line) {
        stream.sessioned(&id);
    }
    if let Some(limit) = adapter.limit(line) {
        stream.limited(limit);
    }
    if let Some(sample) = adapter.context(line) {
        stream.sampled(sample);
    }
}

/// The command that starts the agent, with the agent noted on the stream as the one under way.
/// A container is named once, here, as it is started: the record keeps the name beside the
/// session the agent reports.
fn start_noted<W: Write>(
    workload: &Workload,
    plan: &LaunchPlan,
    environment: &[(String, String)],
    stream: &mut Stream<'_, W>,
) -> Vec<String> {
    let (command, container) = contained_named(plan, environment);
    stream.agent_starting(
        &runtime_name(workload),
        workload.review.is_some(),
        container,
    );
    command
}

/// The runtime a workload asks for, as the record names it: `claude_code`, `pi` or
/// `cortex_code`, and nothing where the workload names none.
fn runtime_name(workload: &Workload) -> String {
    workload
        .runtime
        .as_ref()
        .and_then(|runtime| AgentRuntimeKind::try_from(runtime.kind).ok())
        .map(|kind| kind.as_str_name())
        .and_then(|name| name.strip_prefix("KIND_"))
        .filter(|name| *name != "UNSPECIFIED")
        .map(str::to_lowercase)
        .unwrap_or_default()
}

/// The skill a call of the `Skill` tool loads, as an event with its hash, when it is one of those
/// offered.
fn loaded_skill(adapter: &dyn Adapter, workspace: &Path, kind: &Kind) -> Option<Kind> {
    let name = skill_asked_for(kind)?;
    adapter.skill_named(workspace, &name).map(Kind::SkillLoaded)
}

/// The name of the skill a call of the `Skill` tool asks for.
fn skill_asked_for(kind: &Kind) -> Option<String> {
    let Kind::ToolCall(call) = kind else {
        return None;
    };
    if Tool::of(&call.name) != Tool::Skill {
        return None;
    }
    let input = serde_json::to_value(call.input.as_ref()?).ok()?;
    input["skill"].as_str().map(str::to_owned)
}

/// Stops what the agent left running in the workspace outside its process group, and says each.
fn stop_what_the_agent_left(workspace: &Path, say: impl Fn(&str)) {
    for process in heph::process::stop_processes_under(workspace) {
        say(&format!(
            "stopped process {} the agent left running in {}",
            process.pid,
            process.directory.display()
        ));
    }
}

fn run_untimed<W: Write>(
    adapter: &dyn Adapter,
    workload: &Workload,
    workspace: &Path,
    heartbeat: Duration,
    secrets: &Secrets,
    spent: &Cell<f64>,
    stream_out: &mut Stream<'_, W>,
) -> Result<End, Refused> {
    let limits = workload.limits.as_ref().expect("checked when read");
    let timeout_seconds = limits.timeout.as_ref().expect("checked when read");
    let timeout = Duration::new(
        u64::try_from(timeout_seconds.seconds).unwrap_or(0),
        u32::try_from(timeout_seconds.nanos).unwrap_or(0),
    );
    if let Err(error) = adapter
        .prepare(workload, workspace)
        .and_then(|()| write_clock(workspace, timeout))
        .and_then(|()| write_load_helper(workspace))
        .and_then(|()| write_observe_helper(workload, workspace))
    {
        return Ok(End::Failed(format!(
            "the agent could not be prepared: {error}"
        )));
    }
    say_offered_skills(adapter, workload, workspace, stream_out)?;
    let plan = adapter.plan(workload, workspace);
    let mut environment = environment_for(&plan.env_names, workload, secrets);
    // What `mix`, `npm` and `npx` need to run a workspace's tests: a home and a database.
    environment.extend(crate::toolenv::environment(workload, workspace, |name| {
        std::env::var(name).ok()
    }));

    let command = start_noted(workload, &plan, &environment, stream_out);

    let budget = limits.budget.as_ref().expect("checked when read");
    let out = RefCell::new(stream_out);
    let line_number = Cell::new(0_usize);
    let stopped_because: RefCell<Option<String>> = RefCell::new(None);
    let write_failed: RefCell<Option<std::io::Error>> = RefCell::new(None);

    let emit = |kind: Kind| -> Go {
        match out.borrow_mut().emit(kind) {
            Ok(()) => Go::On,
            Err(error) => {
                *write_failed.borrow_mut() = Some(error);
                Go::Stop
            }
        }
    };

    let ended = heph::container::contained(|| {
        stream_with_input(
            &command,
            Path::new(&plan.working_directory),
            &environment,
            &plan.stdin,
            timeout,
            heartbeat,
            |line| {
                line_number.set(line_number.get() + 1);
                note_line(adapter, line, &mut out.borrow_mut());
                let kinds = match adapter.translate(line) {
                    Ok(kinds) => kinds,
                    Err(error) => {
                        *stopped_because.borrow_mut() = Some(format!(
                            "the agent's output line {} {error}",
                            line_number.get()
                        ));
                        return Go::Stop;
                    }
                };
                // The agent asking for a skill is the skill being loaded: it follows, with its hash.
                let kinds = kinds.into_iter().flat_map(|kind| {
                    let loaded = loaded_skill(adapter, workspace, &kind);
                    std::iter::once(kind).chain(loaded)
                });
                for kind in kinds {
                    if let Kind::Cost(cost) = &kind
                        && cost.unit == budget.unit
                    {
                        spent.set(spent.get() + cost.amount);
                    }
                    if emit(kind) == Go::Stop {
                        return Go::Stop;
                    }
                }
                if spent.get() > budget.amount {
                    *stopped_because.borrow_mut() = Some(over_budget(spent.get(), budget.amount));
                    return Go::Stop;
                }
                Go::On
            },
            || emit(Kind::Heartbeat(Heartbeat {})),
            say,
        )
    })
    .map_err(|error| Refused(format!("waiting for the agent failed: {error}")))?;

    // Whatever the agent left running outside its process group goes too, however it ended,
    // before anything reads the workspace or the next step starts.
    stop_what_the_agent_left(workspace, say);

    if let Some(error) = write_failed.into_inner() {
        return Err(error.into());
    }
    let step = out.borrow().step();
    Ok(end_of(
        ended,
        stopped_because.into_inner(),
        timeout,
        &step,
        plan.command.first().map_or("", String::as_str),
    ))
}

/// How the agent's part of the run ended, from how its process did.
fn end_of(
    ended: Streamed,
    stopped_because: Option<String>,
    timeout: Duration,
    step: &str,
    program: &str,
) -> End {
    match ended {
        Streamed::Exited(0) => End::Done,
        Streamed::Exited(code) => End::Failed(format!("the agent exited with code {code}")),
        Streamed::TimedOut => End::TimedOut(format!(
            "the agent ran for {timeout:?}, the workload's timeout, and was stopped; the step it was in: {step}; {}",
            heph::process::load_average_sentence()
        )),
        Streamed::Stopped => {
            End::Failed(stopped_because.unwrap_or_else(|| "the agent was stopped".to_owned()))
        }
        Streamed::Cancelled => End::Cancelled,
        Streamed::InputFailed(reason) => End::Failed(format!(
            "the agent could not be given its instructions on standard input: {reason}"
        )),
        Streamed::NotRun(_) => End::Failed(format!("the agent could not be started: {program}")),
    }
}

#[cfg(test)]
mod clock_tests {
    use super::clock_script;

    /// What the script says when asked at `now`, for a run of 800 seconds starting at 1000.
    fn told_at(now: u64) -> String {
        let dir = std::env::temp_dir().join(format!("clock-{}-{now}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let script = dir.join("time-left");
        std::fs::write(&script, clock_script(1000, 1800)).expect("write");
        let out = std::process::Command::new("sh")
            .arg(&script)
            .env("TIME_LEFT_NOW", now.to_string())
            .output()
            .expect("run");
        std::fs::remove_dir_all(&dir).ok();
        String::from_utf8(out.stdout).expect("utf8")
    }

    #[test]
    fn the_notices_come_at_half_and_three_quarters() {
        let start = told_at(1000);
        assert!(
            !start.contains("Half") && !start.contains("Three quarters"),
            "{start}"
        );
        let before_half = told_at(1399);
        assert!(!before_half.contains("Half"), "{before_half}");
        let half = told_at(1400);
        assert!(
            half.contains("Half") && !half.contains("Three quarters"),
            "{half}"
        );
        let before = told_at(1599);
        assert!(!before.contains("Three quarters"), "{before}");
        let late = told_at(1600);
        assert!(late.contains("Three quarters"), "{late}");
        assert!(late.contains("Stop verifying"), "{late}");
        assert!(late.contains("what you did not run"), "{late}");
        assert!(told_at(1800).contains("time is up"));
    }
}

#[cfg(test)]
mod observe_helper_tests {
    use super::write_observe_helper_with;
    use contracts::v1alpha1::Workload;

    #[test]
    fn the_executor_is_not_looked_for_when_nothing_is_allowed() {
        let workload = Workload::default();
        let found = write_observe_helper_with(
            &workload,
            std::path::Path::new("/nonexistent/work"),
            Some(std::path::Path::new("/nonexistent/o.toml")),
            || Err(std::io::Error::other("no executable")),
        );
        assert!(found.is_ok(), "{found:?}");
    }
}
