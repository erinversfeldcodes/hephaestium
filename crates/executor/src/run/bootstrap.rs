//! Making the workspace: the clone, the change an earlier attempt left, the manifest, and the setup steps with their retries.

use std::cell::RefCell;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use contracts::v1alpha1::event::Kind;
use contracts::v1alpha1::finished::Outcome;
use contracts::v1alpha1::{Workload, WorkspaceReady};
use heph::caches;
use heph::gate;
use heph::manifest::{self, BootstrapStep, Manifest};
use heph::process::{Ended, Go, Tail, Tick, execute_with_tail};

use super::delivery::resume_delivery;
use super::merge::{Merge, bring_in_base};
use super::{Refused, beating, credential, environment, say};
use crate::cli::Options;
use crate::completeness;
use crate::deliver;
use crate::gap;
use crate::git;
use crate::review;
use crate::secrets::{self, Secrets};
use crate::stream::Stream;
use crate::{findings, toolenv, workload};

/// The options, with what a lost run of this workload left in its own checkout as the change to
/// go on from when asked to. That checkout is cleared, so the workspace can be made.
pub(super) fn with_own_change(options: &Options, id: &str) -> Options {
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
    match git::run_ticking(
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

/// What a run begins with: a workspace made ready for an agent, or how the run ended before there
/// was one to give it (setup that failed, or a delivery that was all it was asked for).
pub(super) enum Begun {
    Ready {
        manifest: Box<Manifest>,
        /// The commit the work is measured from.
        since: String,
        /// What the base brought in that conflicts with the branch, when it did.
        conflict: Option<Merge>,
    },
    Ended(Outcome, String),
}

pub(super) fn begin<W: Write>(
    options: &Options,
    workload: &Workload,
    workspace: &Path,
    secrets: &Secrets,
    deadline: Option<Instant>,
    stream: &mut Stream<'_, W>,
) -> Result<Begun, Refused> {
    if options.resume_delivery {
        let (outcome, reason) =
            resume_delivery(options, workload, workspace, secrets, deadline, stream)?;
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
            Err(Stopped::Failed(reason)) => Begun::Ended(Outcome::Failed, reason),
            Err(Stopped::Asks(reason)) => {
                stream.ask(&reason);
                Begun::Ended(Outcome::Blocked, reason)
            }
        },
    )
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
    let named = deliver::restarted(
        &deliver::named_branch(template, workload)?,
        workload.restart,
    );
    deliver::check_ref(&named, workspace)
}

/// The manifest the workspace holds for the workload, or why it cannot be read.
pub(super) fn read_manifest(workload: &Workload, workspace: &Path) -> Result<Manifest, String> {
    let file = workspace.join(workload::manifest_path(workload));
    let text = fs::read_to_string(&file)
        .map_err(|e| format!("the manifest {} could not be read: {e}", file.display()))?;
    manifest::parse(&text).map_err(|e| format!("the manifest is not valid: {e:?}"))
}

/// Make the home the workspace's tools keep their packages in, one beside the workspaces so that a
/// package fetched for one run is not fetched for the next, and run the manifest's bootstrap steps
/// with them. The inner error is why the steps could not be run; the outer one, that the event of
/// the heartbeat could not be written.
pub(super) fn set_up_tools<W: Write>(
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

/// Why a workspace could not be made ready.
pub(super) enum Stopped {
    /// The run ends failed, for this reason.
    Failed(String),
    /// The run ends blocked, and a person is asked this.
    Asks(String),
}

impl From<String> for Stopped {
    fn from(reason: String) -> Self {
        Self::Failed(reason)
    }
}

/// Choose the image the run's commands are contained in, now that the repository's manifest is
/// read: the image it names, else the worker's own, and say which and why in the log and the
/// record. Nothing where nothing is contained.
fn choose_image<W: Write>(
    options: &Options,
    manifest: &Manifest,
    stream: &mut Stream<'_, W>,
) -> Result<(), Stopped> {
    let Some(default) = heph::container::image() else {
        if let Some(worker) = &manifest.worker {
            say(&format!(
                "the manifest names the worker image {}, which is not used: this run is not contained",
                worker.image
            ));
        }
        return Ok(());
    };
    let named = manifest.worker.as_ref().map(|worker| worker.image.as_str());
    let chosen = crate::worker_image::choose(named, &default).map_err(Stopped::Asks)?;
    say(&format!("worker image {}: {}", chosen.image, chosen.why));
    super::use_image(options, &chosen.image);
    stream.worker_image(&chosen);
    Ok(())
}

/// Give a contained run the database it can reach, and say whether it has one and why. The
/// database the runtime made for the run is on the host and is of no use in a container, so a run
/// whose repository declares that it needs one is given PostgreSQL started from the repository's
/// own image, on a network only this run's containers share. A run that only reads, whose
/// repository declares no need, or whose image holds none, or whose database could not be reached
/// from the run's network, goes on without one and its agent is told so; it is never handed an
/// address its container cannot reach. Nothing where the run is not contained.
fn provide_database(options: &Options, workload: &Workload, manifest: &Manifest) {
    use heph::container_database as database;

    database::set_absence(None);
    if !heph::container::active() {
        return;
    }
    let none = |why: &str| {
        say(&format!("this run has no database: {why}"));
        database::set_absence(Some(why.to_owned()));
    };
    if workload.reads_only() {
        return none("this run only reads");
    }
    if !toolenv::needs_database(manifest) {
        return none("the repository's manifest declares no `DATABASE_URL`");
    }
    let directory = options.record.parent().unwrap_or(Path::new("."));
    let owner = heph::layout::runs_above(directory).unwrap_or(directory);
    let run = heph::run_database::run_name(&workload.id);
    match database::start(&run, &database::owner_of(owner)) {
        Ok(_) => say(&format!(
            "this run has a database of its own, started in a container from its image: {run}"
        )),
        Err(why) => none(&why.to_string()),
    }
}

/// Make the workspace and run the manifest's bootstrap steps in it.
///
/// Returns why the workload cannot go on, as the reason it ends failed, or blocked when a person
/// is asked.
pub(super) fn prepare<W: Write>(
    options: &Options,
    workload: &Workload,
    workspace: &Path,
    secrets: &Secrets,
    stream: &mut Stream<'_, W>,
) -> Result<(Manifest, String, Option<Merge>), Stopped> {
    if options.container.required && options.container.image.is_none() {
        return Err(Stopped::Failed(NO_CONTAINER.to_owned()));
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
        Ok::<_, String>((git::head(workspace)?, conflict, continued))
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
    choose_image(options, &manifest, stream)?;
    provide_database(options, workload, &manifest);
    toolenv::probe_tools();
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

pub(super) fn clone(
    options: &Options,
    secrets: &Secrets,
    workload: &Workload,
    workspace: &Path,
    tick: &mut Tick<'_>,
) -> Result<(), String> {
    let repository = crate::workload::repository(workload);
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
    git::run_ticking(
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
    for file in [
        deliver::MESSAGE_FILE,
        deliver::RESOLUTION_FILE,
        deliver::QUESTION_FILE,
        deliver::DESCRIPTION_FILE,
        review::VERDICT_FILE,
        completeness::VERDICT_FILE,
        gap::STEP_FILE,
        findings::FILE,
        crate::followups::FILE,
    ] {
        text.push_str(file);
        text.push('\n');
    }
    fs::write(&exclude, text)
        .map_err(|e| format!("could not keep the commit message out of the changes: {e}"))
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
