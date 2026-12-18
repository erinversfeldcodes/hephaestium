//! `heph worker`: do the work a hosted control plane gives this machine.
//!
//! The worker opens every connection. It asks the control plane for a workload, runs the
//! executor on it as `heph run` does, sends the executor's events in order as they come, keeps
//! the lease alive, and sends the run record at the end. Model keys, the code host's token and
//! the repository's own scripts stay on this machine: the worker reads the executor's secrets
//! only to hand the executor the files they are in, and sends nothing but what the executor
//! wrote, which has already had every secret it holds taken out.

use std::cell::Cell;
use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher as _, Hasher as _};
use std::io::{BufRead as _, BufReader};
use std::os::unix::fs::DirBuilderExt as _;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rustix::process::{Pid, Signal, kill_process};
use serde_json::Value;

use crate::build_sizes::BuildSizes;
use crate::container_database;
use crate::layout;
use crate::link::{Claim, Client, Failure, Token};
use crate::run::{self, CONTAINER_VARIABLE};
use crate::run_database::{self, Given, Without};
use crate::run_lock;
use crate::workspaces;

/// The variable the device token is given in.
pub const TOKEN_VARIABLE: &str = "HEPH_WORKER_TOKEN";

/// The variable that names a file the device token is in.
pub const TOKEN_FILE_VARIABLE: &str = "HEPH_WORKER_TOKEN_FILE";

/// Where the token is looked for, under the configuration directory, when no variable says.
const TOKEN_FILE: &str = "worker-token";

/// The first wait after a failure to reach the control plane, which doubles each time.
const BACKOFF_FIRST: Duration = Duration::from_secs(1);

/// The longest wait between tries.
const BACKOFF_LONGEST: Duration = Duration::from_secs(60);

/// The longest wait between tries of a request that belongs to a run in progress, which must be
/// made again well inside the lease.
const BACKOFF_IN_A_RUN: Duration = Duration::from_secs(5);

/// A claim that is answered with none sooner than this after it was asked is not a long poll
/// that waited, so the next one is not made at once.
const SHORTEST_POLL: Duration = Duration::from_secs(1);

/// How long claiming waits after a usage limit whose reset the runtime did not give. A run the
/// limit refuses ends within seconds, so trying once more this often costs little, and the
/// shortest of the limits is five hours long.
const LIMIT_UNKNOWN_RESET: Duration = Duration::from_mins(15);

/// When claiming may start again after a usage limit, in seconds since 1970; zero for no
/// limit. One for the whole process: every slot spends the same account.
static CLAIM_AGAIN_AT: AtomicI64 = AtomicI64::new(0);

fn seconds_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
        })
}

/// Take note of a run that ended because the usage limit refused it, and stop claiming until
/// the limit resets. The line is the run's own `finished` event.
fn note_limit(line: &str) {
    if !line.contains("OUTCOME_LIMITED") {
        return;
    }
    let Ok(event) = serde_json::from_str::<contracts::v1alpha1::Event>(line) else {
        return;
    };
    let Some(contracts::v1alpha1::event::Kind::Finished(finished)) = event.kind else {
        return;
    };
    if finished.outcome != contracts::v1alpha1::finished::Outcome::Limited as i32 {
        return;
    }
    let until = finished.resets_at.map_or_else(
        || seconds_now() + i64::try_from(LIMIT_UNKNOWN_RESET.as_secs()).unwrap_or(0),
        |at| at.seconds,
    );
    CLAIM_AGAIN_AT.fetch_max(until, Ordering::SeqCst);
    if until > seconds_now() {
        let said = serde_json::to_string(&pbjson_types::Timestamp {
            seconds: until,
            nanos: 0,
        })
        .unwrap_or_default();
        eprintln!(
            "heph: worker: Claude's usage limit was reached; claiming nothing until {}",
            said.trim_matches('"')
        );
    }
}

/// How long an executor that has been told to stop is given before it is killed.
const GRACE: Duration = Duration::from_secs(10);

/// The most events sent in one request.
const MOST_EVENTS: usize = 500;

/// How often what is waited for is looked at: a stop, a line from the executor.
const LOOK: Duration = Duration::from_millis(100);

/// The variable that sets how many workloads this worker runs at once, when no flag does.
pub const WORKLOADS_VARIABLE: &str = "HEPH_WORKER_WORKLOADS";

/// How many workloads a worker runs at once when nothing says.
pub const DEFAULT_WORKLOADS: usize = 1;

/// The most workloads a worker may be asked to run at once.
///
/// This is a guard against a typing mistake, so that `--workloads 640` does not start
/// hundreds of model sessions and workspaces. It is not a measured limit, and nothing was
/// measured to choose it: the right number depends on the machine and is the person's to
/// choose. What each slot costs is one workspace on disk and one model session, and in
/// practice the worker's memory and the model's rate limit are what bound it.
pub const MOST_WORKLOADS: usize = 64;

/// What `run` was asked to do.
pub struct Options {
    pub control_plane: String,
    pub runs_dir: Option<PathBuf>,
    pub executor: Option<PathBuf>,
    /// How many workloads may run at once, from 1 to [`MOST_WORKLOADS`].
    pub workloads: usize,
    /// How long a run's workspace is kept after the run was last written.
    pub keep_runs_for: Duration,
    /// The free space, in bytes, under the runs directory below which no claim is made.
    pub min_free: u64,
    /// Where agents run.
    pub containment: Containment,
}

/// Where a worker's agents run, as the command line says it: each flag as it was given, whether
/// or not they can be taken together. [`Containment::from_flags`] says whether they can.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ContainmentFlags {
    /// The image the agent, the setup and the gates run in, when the environment does not name one.
    pub image: Option<String>,
    /// The internal Docker network, and the proxy on it that allows what a run needs.
    pub network: Option<String>,
    pub proxy: Option<String>,
    /// Said by the operator: the container's network is not limited.
    pub open_network: bool,
    /// Said by the operator: agents run with no container, and so with no filesystem or network
    /// boundary.
    pub uncontained: bool,
}

/// Where a worker's agents run: in a container, which is what the executor is told to require, or
/// with no boundary, which the worker's operator must say.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Containment {
    /// Nothing was said. The executor is told to require a container, and the image is the one
    /// the environment names, if it names one; a worker with none fails every workload before
    /// its agent starts, and says so.
    #[default]
    Required,
    /// An image was given, and how its network is limited.
    Container(Container),
    /// The operator said there is no container.
    Uncontained,
}

/// A container the agents run in, as the command line gave it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Container {
    /// The image the agent, the setup and the gates run in.
    pub image: String,
    /// The internal Docker network, and the proxy on it that allows what a run needs.
    pub network: Option<String>,
    pub proxy: Option<String>,
    /// Said by the operator: the container's network is not limited.
    pub open_network: bool,
}

impl Containment {
    /// What the flags say, when they can be taken together.
    ///
    /// # Errors
    ///
    /// Says that an image and `--uncontained` were both given, that `--uncontained` was given
    /// while the environment names an image, or that a container's network was given without an
    /// image.
    pub fn from_flags(flags: &ContainmentFlags) -> Result<Self, String> {
        if flags.image.is_some() && flags.uncontained {
            return Err(
                "--container and --uncontained say opposite things: give one of them".to_owned(),
            );
        }
        // The executor reads the same variable, so an image in the environment would still run
        // the agents in a container while the start-up line, and the person, believed there was
        // none.
        if flags.uncontained && run::environment(CONTAINER_VARIABLE).is_some() {
            return Err(format!(
                "--uncontained says there is no container, and {CONTAINER_VARIABLE} names an image: unset one of them"
            ));
        }
        let image = match &flags.image {
            Some(image) => image,
            None if flags.network.is_some() || flags.proxy.is_some() || flags.open_network => {
                return Err(
                    "--container-network, --container-proxy and --container-open-network go with --container IMAGE"
                        .to_owned(),
                );
            }
            None if flags.uncontained => return Ok(Self::Uncontained),
            None => return Ok(Self::Required),
        };
        Ok(Self::Container(Container {
            image: image.clone(),
            network: flags.network.clone(),
            proxy: flags.proxy.clone(),
            open_network: flags.open_network,
        }))
    }

    /// The image agents run in: the flag's, else the environment's the executor reads.
    fn image(&self) -> Option<String> {
        match self {
            Self::Container(container) => Some(container.image.clone()),
            Self::Required | Self::Uncontained => run::environment(CONTAINER_VARIABLE),
        }
    }

    /// What the executor is given: the container flags, and that it must have a container unless
    /// the worker was told there is none.
    fn arguments(&self) -> Vec<String> {
        match self {
            Self::Required => vec!["--require-container".to_owned()],
            Self::Uncontained => Vec::new(),
            Self::Container(container) => {
                let mut words = vec!["--container".to_owned(), container.image.clone()];
                for (flag, value) in [
                    ("--container-network", &container.network),
                    ("--container-proxy", &container.proxy),
                ] {
                    if let Some(value) = value {
                        words.extend([flag.to_owned(), value.clone()]);
                    }
                }
                if container.open_network {
                    words.push("--container-open-network".to_owned());
                }
                words.push("--require-container".to_owned());
                words
            }
        }
    }

    /// What the worker says when it starts, so that how it was started shows in its log.
    fn start_up_line(&self) -> String {
        match (self.image(), self) {
            (Some(image), _) => {
                format!("heph: worker: agents run only in a container (image {image})")
            }
            (None, Self::Uncontained) => "heph: worker: started --uncontained: agents run with no container, so with no filesystem or network boundary".to_owned(),
            (None, Self::Required | Self::Container(_)) => "heph: worker: agents run only in a container, and no image is set: every workload will fail before its agent starts until the worker is started with --container IMAGE or, knowing there is no filesystem or network boundary, with --uncontained".to_owned(),
        }
    }
}

/// The variable that sets the free-space floor in gigabytes, when no flag does.
pub const MIN_FREE_VARIABLE: &str = "HEPH_WORKER_MIN_FREE_GB";

/// The free-space floor, in gigabytes (10^9 bytes), when nothing says: 5.
///
/// Measured on 2026-11-25: the 95 kept workspaces of runs that had not completed held
/// 92.5 GB, 0.97 GB each on average, so the floor is about five such runs. That is an
/// average of what was left behind, not a run's peak, which has not been measured. A
/// floor of 0 never refuses a claim.
pub const DEFAULT_MIN_FREE_GB: u64 = 5;

const BYTES_PER_GB: u64 = 1_000_000_000;

/// The free-space floor in bytes: the flag's number of gigabytes, else the variable's,
/// else [`DEFAULT_MIN_FREE_GB`].
///
/// # Errors
///
/// Returns why the setting is refused: it is not a whole number of gigabytes.
pub fn min_free(flag: Option<&str>) -> Result<u64, String> {
    min_free_from(flag, run::environment(MIN_FREE_VARIABLE).as_deref())
}

fn min_free_from(flag: Option<&str>, variable: Option<&str>) -> Result<u64, String> {
    let (text, from) = match (flag, variable) {
        (Some(text), _) => (text, "--min-free-gb"),
        (None, Some(text)) => (text, MIN_FREE_VARIABLE),
        (None, None) => return Ok(DEFAULT_MIN_FREE_GB * BYTES_PER_GB),
    };
    let gigabytes: u64 = text
        .trim()
        .parse()
        .map_err(|_| format!("{from}: {text:?} is not a whole number of gigabytes"))?;
    Ok(gigabytes.saturating_mul(BYTES_PER_GB))
}

/// The bytes a new run may use on the filesystem that holds `runs`, read from the nearest
/// directory of it that exists, since the first run makes the runs directory.
fn free_bytes(runs: &Path) -> Result<u64, String> {
    let mut near = runs;
    while !near.is_dir() {
        near = near
            .parent()
            .ok_or_else(|| format!("no directory of {} exists", runs.display()))?;
    }
    let stat = rustix::fs::statvfs(near).map_err(|error| format!("{}: {error}", near.display()))?;
    Ok(stat.f_bavail.saturating_mul(stat.f_frsize))
}

/// What a claim needs free under the runs directory: the floor, and room for the build of each
/// run in flight and of the new one, at the size the largest build output recently removed had.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Need {
    /// The fixed floor, which stays the least.
    floor: u64,
    /// The largest build output recently removed; 0 for a worker that has never seen one.
    per_run: u64,
    /// The runs this worker has going.
    in_flight: usize,
}

impl Need {
    /// Only the fixed floor: no run seen, none going.
    #[cfg(test)]
    const fn floor(floor: u64) -> Self {
        Self {
            floor,
            per_run: 0,
            in_flight: 0,
        }
    }

    /// The bytes that must be free: the floor plus `per_run` for each run in flight and one more.
    fn bytes(self) -> u64 {
        self.floor
            .saturating_add(self.per_run.saturating_mul(self.in_flight as u64 + 1))
    }

    /// What is said of the figures.
    fn says(self) -> String {
        if self.per_run == 0 {
            format!("the floor of {} bytes", self.floor)
        } else {
            format!(
                "{} bytes needed: the floor of {} plus {} for each of {} runs in flight and the new one (the size of a run is remembered in .build-sizes.json in the runs directory; delete that file to forget it)",
                self.bytes(),
                self.floor,
                self.per_run,
                self.in_flight
            )
        }
    }
}

/// Whether a claim may be made now. `refusing` remembers that the last look found too little
/// room, so that the refusal is said once and the return is said once, not every poll. `tell` is
/// called at those two moments only, with whether the worker is now refusing, the bytes free and
/// the bytes needed, so that whoever watches the workers is told what the log says. A reading that
/// fails does not stop work: it is said and the claim goes ahead.
fn has_room(
    reading: &dyn Fn() -> Result<u64, String>,
    need: Need,
    refusing: &mut bool,
    log: &mut dyn std::io::Write,
    tell: &dyn Fn(bool, u64, u64),
) -> bool {
    let free = match reading() {
        Ok(free) => free,
        Err(message) => {
            let _ = writeln!(
                log,
                "heph: worker: could not read the free disk space ({message}); not checking it"
            );
            return true;
        }
    };
    let needed = need.bytes();
    if free < needed {
        if !*refusing {
            let _ = writeln!(
                log,
                "heph: worker: not claiming: {free} bytes free under the runs directory is below {}; a run could fail with no space left",
                need.says()
            );
            tell(true, free, needed);
        }
        *refusing = true;
        return false;
    }
    if *refusing {
        let _ = writeln!(
            log,
            "heph: worker: claiming again: {free} bytes free is at or above {}",
            need.says()
        );
        tell(false, free, needed);
    }
    *refusing = false;
    true
}

/// The variable that sets how many hours a finished run keeps its workspace, when no flag does.
pub const KEEP_RUNS_VARIABLE: &str = "HEPH_WORKER_KEEP_RUNS_HOURS";

/// The name it had when it was a number of days. A value set under it is refused: read as
/// hours it would delete what the person meant to keep.
pub const FORMER_KEEP_RUNS_VARIABLE: &str = "HEPH_WORKER_KEEP_RUNS";

/// How often the worker looks for workspaces to clear. A workspace is kept an hour by
/// default, so looking six times as often removes one within ten minutes of its time. A look
/// that finds nothing only walks the run directories; one that finds something asks the control
/// plane once.
const CLEAR_EVERY: Duration = Duration::from_mins(10);

/// How long finished runs keep their workspaces: the flag's number of hours, else the
/// variable's, else [`workspaces::DEFAULT_KEEP_HOURS`].
///
/// # Errors
///
/// Returns why the setting is refused: it is not a whole number of hours.
pub fn keep_runs_for(flag: Option<&str>) -> Result<Duration, String> {
    if run::environment(FORMER_KEEP_RUNS_VARIABLE).is_some() {
        return Err(format!(
            "{FORMER_KEEP_RUNS_VARIABLE} was a number of days and is no longer read: set {KEEP_RUNS_VARIABLE} to a number of hours"
        ));
    }
    keep_runs_from(flag, run::environment(KEEP_RUNS_VARIABLE).as_deref())
}

fn keep_runs_from(flag: Option<&str>, variable: Option<&str>) -> Result<Duration, String> {
    let (text, from) = match (flag, variable) {
        (Some(text), _) => (text, "--keep-runs-hours".to_owned()),
        (None, Some(text)) => (text, KEEP_RUNS_VARIABLE.to_owned()),
        (None, None) => return Ok(Duration::from_secs(workspaces::DEFAULT_KEEP_HOURS * 3600)),
    };
    let hours: u64 = text
        .trim()
        .parse()
        .map_err(|_| format!("{from}: {text:?} is not a whole number of hours"))?;
    Ok(Duration::from_secs(hours.saturating_mul(3600)))
}

/// Remove the checkouts that are due, except those the control plane says it still needs.
/// When it cannot say, nothing is removed. Done on a timer and again before each run, to make
/// room for it.
fn clear_checkouts(client: &Client, runs: &Path, keep: Duration, floor: u64) {
    let due = workspaces::due_for_worker(runs, keep, std::time::SystemTime::now());
    if due.is_empty() {
        // Nothing to remove is worth telling only of a worker that is short of room: that is
        // how a person sees that its space is not in workspaces it may remove.
        tell_cleanup(
            client,
            &workspaces::Swept::default(),
            under_floor(runs, floor),
        );
        return;
    }
    let ids: Vec<String> = due.iter().map(|run| run.id.clone()).collect();
    let held = match client.held(&ids) {
        Ok(held) => held,
        Err(failure) => {
            eprintln!(
                "heph: worker: could not ask which workspaces are still needed ({failure}); none was removed"
            );
            return;
        }
    };
    let due: Vec<workspaces::Due> = due
        .into_iter()
        .filter(|run| !held.contains(&run.id))
        .collect();
    let swept = workspaces::remove(&due);
    for warning in &swept.warnings {
        eprintln!("heph: warning: {warning}");
    }
    if let Some(said) = swept.said() {
        println!("heph: worker: {said}");
    }
    tell_cleanup(client, &swept, under_floor(runs, floor));
}

/// Whether the disk under the runs directory is below the floor now. A reading that cannot be
/// made, or no floor, is not below it.
fn under_floor(runs: &Path, floor: u64) -> bool {
    floor > 0 && free_bytes(runs).is_ok_and(|free| free < floor)
}

/// Tell the control plane what a clean-up did, when it removed something or the disk is short of
/// room. A notice that does not get through, or that an older control plane does not know, is
/// not worth a stop.
fn tell_cleanup(client: &Client, swept: &workspaces::Swept, short_of_room: bool) {
    if swept.deleted > 0 || short_of_room {
        let _ = client.cleanup(swept.deleted, swept.freed);
    }
}

/// How many workloads to run at once: the flag's value, else the variable's, else one.
///
/// # Errors
///
/// Returns why the number is refused: it is not a whole number, it is zero, or it is above
/// [`MOST_WORKLOADS`].
pub fn workloads(flag: Option<&str>) -> Result<usize, String> {
    workloads_from(flag, run::environment(WORKLOADS_VARIABLE).as_deref())
}

fn workloads_from(flag: Option<&str>, variable: Option<&str>) -> Result<usize, String> {
    let (text, from) = match (flag, variable) {
        (Some(text), _) => (text, "--workloads".to_owned()),
        (None, Some(text)) => (text, WORKLOADS_VARIABLE.to_owned()),
        (None, None) => return Ok(DEFAULT_WORKLOADS),
    };
    let number: usize = text.trim().parse().map_err(|_| {
        format!("{from}: {text:?} is not a whole number of workloads, from 1 to {MOST_WORKLOADS}")
    })?;
    check_workloads(number).map_err(|message| format!("{from}: {message}"))
}

fn check_workloads(number: usize) -> Result<usize, String> {
    if number == 0 {
        Err(
            "a worker must be able to run at least one workload at once, so 0 is refused"
                .to_owned(),
        )
    } else if number > MOST_WORKLOADS {
        Err(format!(
            "{number} is above the most a worker may run at once, {MOST_WORKLOADS}: each one holds a workspace on disk and a model session"
        ))
    } else {
        Ok(number)
    }
}

/// The device token: from `HEPH_WORKER_TOKEN`, else the file `HEPH_WORKER_TOKEN_FILE` names,
/// else `worker-token` under the configuration directory. A file must be one only its owner
/// can read. It is never taken from an argument, which a process listing would show, and no
/// message made here holds it.
///
/// # Errors
///
/// Returns where to put the token when there is none, or what is wrong with the one given.
pub fn token() -> Result<Token, String> {
    token_from(
        run::environment(TOKEN_VARIABLE),
        run::environment(TOKEN_FILE_VARIABLE),
        run::config_dir().map(|dir| dir.join(TOKEN_FILE)),
    )
}

fn token_from(
    variable: Option<String>,
    named_file: Option<String>,
    default_file: Option<PathBuf>,
) -> Result<Token, String> {
    match (variable, named_file) {
        (Some(_), Some(_)) => Err(format!(
            "{TOKEN_VARIABLE} and {TOKEN_FILE_VARIABLE} are both set: give one"
        )),
        (Some(value), None) => Ok(Token::new(value.trim().to_owned())),
        (None, Some(path)) => read_token(Path::new(&path), TOKEN_FILE_VARIABLE),
        (None, None) => match default_file.clone().filter(|path| path.is_file()) {
            Some(path) => read_token(&path, "the token file"),
            None => Err(format!(
                "no device token: set {TOKEN_VARIABLE}, or {TOKEN_FILE_VARIABLE} to a file only you can read, or put the token in {} (mode 600). A signed-in person makes one in the control plane",
                default_file.map_or_else(
                    || format!("~/.config/hephaestium/{TOKEN_FILE}"),
                    |path| path.display().to_string()
                )
            )),
        },
    }
}

fn read_token(path: &Path, what: &str) -> Result<Token, String> {
    let shown = path.display();
    let metadata = std::fs::metadata(path).map_err(|error| format!("{what}: {shown}: {error}"))?;
    if !metadata.is_file() {
        return Err(format!("{what}: {shown} is not a regular file"));
    }
    if metadata.mode() & 0o077 != 0 {
        return Err(format!(
            "{what}: {shown} can be read by others (mode {:03o}); run: chmod 600 {shown}",
            metadata.mode() & 0o777
        ));
    }
    let text =
        std::fs::read_to_string(path).map_err(|error| format!("{what}: {shown}: {error}"))?;
    let value = text.trim();
    if value.is_empty() {
        return Err(format!("{what}: {shown} is empty"));
    }
    Ok(Token::new(value.to_owned()))
}

/// How long to wait after the `failures`th failure in a row to do something: it doubles from
/// `first` up to `longest`, and is made random between half of that and all of it, so that
/// machines that lost the same connection together do not all come back together.
fn backoff(failures: u32, first: Duration, longest: Duration) -> Duration {
    let doubled = first.saturating_mul(2_u32.saturating_pow(failures.saturating_sub(1)));
    let wait = doubled.min(longest);
    // A random number from the standard library's own seeded hasher: nothing here needs more.
    let random = RandomState::new().build_hasher().finish();
    #[expect(
        clippy::cast_precision_loss,
        reason = "a fraction of a wait does not need all 64 bits"
    )]
    let fraction = (random >> 11) as f64 / (1_u64 << 53) as f64;
    wait.mul_f64(0.5 + fraction / 2.0)
}

/// Wait, looking for a stop. False when there was one.
fn pause(wait: Duration, stop: &dyn Fn() -> bool) -> bool {
    let until = Instant::now() + wait;
    while Instant::now() < until {
        if stop() {
            return false;
        }
        std::thread::sleep(LOOK.min(until.saturating_duration_since(Instant::now())));
    }
    !stop()
}

/// What a claim that was made on a thread of its own came to.
enum Asked {
    Answer(Result<Option<Claim>, Failure>),
    Stopped,
}

/// Ask for a workload without being held by the wait when a stop comes. A claim that is
/// answered after the stop is dropped, and the control plane's lease on it lapses.
fn ask(client: &Client, slots: usize, stop: &dyn Fn() -> bool) -> Asked {
    let (sender, answer) = mpsc::channel();
    let client = client.clone();
    std::thread::spawn(move || {
        let _ = sender.send(client.claim(slots));
    });
    loop {
        if stop() {
            return Asked::Stopped;
        }
        match answer.recv_timeout(LOOK) {
            Ok(answer) => return Asked::Answer(answer),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                return Asked::Answer(Err(Failure::Trouble(
                    "the claim ended without an answer".to_owned(),
                )));
            }
        }
    }
}

/// Claim workloads and run them until told to stop.
///
/// A worker has as many slots as it may run workloads at once. Each slot claims on its own,
/// runs what it is given in a workspace of its own, and holds a lease of its own, so one
/// finishing, failing or being stopped does not touch another. A stop reaches every slot, and
/// each gives back what it holds. A claim whose answer is lost is never run: the worker never
/// saw it, and the control plane's lease on it lapses.
///
/// # Errors
///
/// Returns why the worker cannot go on: the number of workloads is refused, the address is
/// unusable, the executor's secrets are missing, or the control plane does not accept the token.
pub fn run(
    options: &Options,
    token: Token,
    stop: &(dyn Fn() -> bool + Sync),
) -> Result<(), String> {
    check_workloads(options.workloads)?;
    let client = Client::new(&options.control_plane, token)?;
    // Found out before anything is claimed, so that a worker that could not deliver does not
    // take work it will only fail.
    run::secret_files()?;
    if run::environment(run_database::FORMER_SERVER_VARIABLE).is_some() {
        eprintln!(
            "heph: worker: {} is no longer used; runs are given databases on a Postgres of the worker's own",
            run_database::FORMER_SERVER_VARIABLE
        );
    }

    drop_stray_databases(&run::runs_dir(options.runs_dir.as_deref())?);
    println!("{}", options.containment.start_up_line());

    // Set when one slot finds the worker cannot go on, which ends the others too.
    let halted = AtomicBool::new(false);
    // The workloads being served, by all the slots, so that a slot knows what the others will use.
    let in_flight = AtomicUsize::new(0);
    let stopping = || halted.load(Ordering::Relaxed) || stop();
    let slots = options.workloads;
    let runs = run::runs_dir(options.runs_dir.as_deref())?;
    let results: Vec<Result<(), String>> = std::thread::scope(|scope| {
        // Clearing never ends the worker: what it cannot do is said and tried again later.
        let clearing = scope.spawn(|| {
            loop {
                clear_checkouts(&client, &runs, options.keep_runs_for, options.min_free);
                // What a person did in a run after it ended is told to the control plane here
                // if `heph attach` could not, so a control plane that was down is caught up.
                let told = crate::session_report::report_pending(&client, &runs);
                if told > 0 {
                    println!("heph: worker: reported {told} interactive session(s)");
                }
                if !pause(CLEAR_EVERY, &stopping) {
                    break;
                }
            }
            Ok(())
        });
        let handles: Vec<_> = (0..slots)
            .map(|_| {
                scope.spawn(|| {
                    let result = slot(&client, options, slots, &in_flight, &stopping);
                    if result.is_err() {
                        halted.store(true, Ordering::Relaxed);
                    }
                    result
                })
            })
            .collect();
        let mut handles = handles;
        handles.push(clearing);
        handles
            .into_iter()
            .map(|handle| {
                handle
                    .join()
                    .unwrap_or_else(|_| Err("a workload slot stopped unexpectedly".to_owned()))
            })
            .collect()
    });
    results.into_iter().collect::<Result<Vec<()>, String>>()?;
    Ok(())
}

/// Report and stop the processes whose working directory is under a run directory that nobody
/// holds: a run that has finished, however it ended, or whose worker died, started nothing that
/// should still be running. The executor stops its own run's processes; this catches those that
/// escaped it, or that an executor which was itself killed never got to stop. A directory held by
/// any process, this worker or another on the machine, is a live run and is left alone.
fn stop_what_finished_runs_left(options: &Options) {
    stop_what_finished_runs_left_logging(options, &mut std::io::stderr());
}

/// As `stop_what_finished_runs_left`, saying each stop to `log`.
fn stop_what_finished_runs_left_logging(options: &Options, log: &mut dyn std::io::Write) {
    let Ok(runs) = run::runs_dir(options.runs_dir.as_deref()) else {
        return;
    };
    let Ok(root) = runs.canonicalize() else {
        return;
    };
    for found in crate::process::processes_under(&root) {
        // A run directory is `<runs>/<repository>/<ticket>-<id>`.
        let run: PathBuf = found
            .directory
            .strip_prefix(&root)
            .map(|inside| inside.components().take(2).collect())
            .unwrap_or_default();
        let run = root.join(run);
        if crate::run_lock::is_held(&run) {
            continue;
        }
        // A log that cannot be written (a closed stderr, a full pipe) must not
        // stop the sweep from stopping the process, so the error is ignored.
        let _ = writeln!(
            log,
            "heph: worker: stopping process {}, left running in {}: nobody holds the run {}, so it is taken for finished",
            found.pid,
            found.directory.display(),
            run.display()
        );
        crate::process::kill_found(&found);
    }
}

/// One slot: claim a workload, run it, and ask again, until told to stop.
fn slot(
    client: &Client,
    options: &Options,
    slots: usize,
    in_flight: &AtomicUsize,
    stop: &dyn Fn() -> bool,
) -> Result<(), String> {
    slot_reading(
        client,
        options,
        slots,
        in_flight,
        stop,
        &|| free_bytes(&run::runs_dir(options.runs_dir.as_deref())?),
        &mut std::io::stderr(),
    )
}

/// As `slot`, with the free-space reading and the log given, so that a test can stub the
/// reading and read what was said.
fn slot_reading(
    client: &Client,
    options: &Options,
    slots: usize,
    in_flight: &AtomicUsize,
    stop: &dyn Fn() -> bool,
    reading: &dyn Fn() -> Result<u64, String>,
    log: &mut dyn std::io::Write,
) -> Result<(), String> {
    let mut failures: u32 = 0;
    let mut refusing = false;
    let mut limited = false;
    let build_sizes = run::runs_dir(options.runs_dir.as_deref())
        .map(|runs| BuildSizes::in_runs(&runs))
        .ok();
    while !stop() {
        stop_what_finished_runs_left(options);
        if seconds_now() < CLAIM_AGAIN_AT.load(Ordering::SeqCst) {
            // Said once for each limit, where the worker would have asked for work, so that a
            // person reading the log, and a test, can see that it held back and did not merely
            // not get round to it.
            if !limited {
                limited = true;
                let _ = writeln!(
                    log,
                    "heph: worker: the usage limit still holds, so no work is asked for"
                );
            }
            pause(SHORTEST_POLL, stop);
            continue;
        }
        limited = false;
        // Looked at when the worker would next ask for work, on the pace it already keeps.
        // The control plane cannot see a worker's disk, and a worker under the floor claims
        // nothing, so it is told here; a notice that does not get through is not worth a stop.
        let tell = |refusing: bool, free: u64, floor: u64| {
            let _ = client.disk(refusing, free, floor);
        };
        // The claim made is not known before it is made, so what a run will take is the largest
        // of any repository's: the worker cannot ask for the repository it has room for.
        let need = Need {
            floor: options.min_free,
            per_run: build_sizes.as_ref().map_or(0, |sizes| sizes.largest(None)),
            in_flight: in_flight.load(Ordering::SeqCst),
        };
        if !has_room(reading, need, &mut refusing, log, &tell) {
            pause(SHORTEST_POLL, stop);
            continue;
        }
        let asked_at = Instant::now();
        let claim = match ask(client, slots, stop) {
            Asked::Stopped => break,
            Asked::Answer(Ok(claim)) => {
                failures = 0;
                claim
            }
            Asked::Answer(Err(Failure::Denied)) => {
                return Err(
                    "the control plane does not accept the device token: it was revoked or is not one it made"
                        .to_owned(),
                );
            }
            Asked::Answer(Err(failure)) => {
                failures = failures.saturating_add(1);
                let wait = backoff(failures, BACKOFF_FIRST, BACKOFF_LONGEST);
                eprintln!(
                    "heph: worker: could not claim ({failure}); trying again in {} seconds",
                    wait.as_secs().max(1)
                );
                pause(wait, stop);
                continue;
            }
        };
        let Some(claim) = claim else {
            if asked_at.elapsed() < SHORTEST_POLL {
                pause(SHORTEST_POLL, stop);
            }
            continue;
        };
        // A stop that came while the answer was on its way: nothing is started.
        if stop() {
            break;
        }
        let _going = Going::begin(in_flight);
        if let Err(message) = serve(client, &claim, options, stop) {
            eprintln!("heph: worker: workload {}: {message}", claim.id);
        }
    }
    Ok(())
}

/// One more workload being served, for as long as this is held.
struct Going<'a>(&'a AtomicUsize);

impl<'a> Going<'a> {
    fn begin(count: &'a AtomicUsize) -> Self {
        count.fetch_add(1, Ordering::SeqCst);
        Self(count)
    }
}

impl Drop for Going<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// The command that runs a claimed workload: it continues the earlier change this worker
/// kept for the ticket, if any, and is given the run's database and nothing that speaks for
/// this machine to the control plane, which neither it nor the agent and scripts under it
/// may hold.
fn executor_for(
    executor: &Path,
    directory: &Path,
    id: &str,
    offered: Vec<(String, PathBuf)>,
    database: Option<&Given>,
    log: std::fs::File,
    own: Option<workspaces::Continuation>,
) -> std::process::Command {
    // A ticket started again begins from the base, carrying no earlier attempt's change.
    let continued = own.or_else(|| {
        (!started_again(directory))
            .then(|| earlier_change_of(directory, id))
            .flatten()
    });
    let mut command = run::executor_command(
        executor,
        &directory.join("workload.json"),
        &directory.join("work"),
        &directory.join("record.json"),
        offered,
        continued.as_ref(),
    );
    command
        .env_remove(TOKEN_VARIABLE)
        .env_remove(TOKEN_FILE_VARIABLE)
        .env_remove(run_database::URL_VARIABLE)
        .env_remove(run_database::FORMER_SERVER_VARIABLE)
        .stderr(Stdio::from(log));
    if let Some(database) = database {
        command.env(run_database::URL_VARIABLE, database.url());
    }
    command
}

/// Do something slow before the executor starts, such as waiting for the cluster another run
/// holds or making it for the first time, and renew the lease while it takes, so that the
/// control plane does not take the workload back for a worker that is only waiting. What is
/// answered to a renewal is not acted on here: the run is looked at again once it has started.
fn keeping_the_lease<T: Send>(
    client: &Client,
    claim: &Claim,
    work: impl FnOnce() -> T + Send,
) -> T {
    // The sender is dropped when the work ends, however it ends (a panic included), which is what
    // ends the heartbeat: it waits a quarter of the lease for that, and sends one when it does not
    // come.
    let (finished, ended) = std::sync::mpsc::channel::<()>();
    std::thread::scope(|scope| {
        scope.spawn(move || {
            let every = claim.heartbeat_every().max(Duration::from_millis(10));
            while ended.recv_timeout(every) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                let _ = client.heartbeat(&claim.id);
            }
        });
        let result = work();
        drop(finished);
        result
    })
}

/// The database a workload is run against, dropped when what is returned is. A run that only
/// reads is given none. A machine with no Postgres server runs without one, and the agent is
/// told it has none.
///
/// # Errors
///
/// Returns why the run is not to be started: the role made for it could drop what it did not.
fn database_for(claim: &Claim, directory: &Path) -> Result<Option<Given>, String> {
    let reads_only = contracts::READ_ONLY_KINDS
        .iter()
        .any(|key| !claim.workload[*key].is_null());
    if reads_only {
        return Ok(None);
    }
    // A run's directory is `<runs>/<repository>/<ticket>-<id>`.
    let runs = layout::runs_above(directory)
        .ok_or("the run's directory has no runs directory above it")?;
    match Given::to(&claim.id, runs, run::environment) {
        Ok(database) => Ok(Some(database)),
        Err(Without::Unavailable(why)) => {
            eprintln!(
                "heph: worker: workload {} is run with no database: {why}",
                claim.id
            );
            Ok(None)
        }
        Err(Without::Unsafe(why)) => Err(format!("not started: {why}")),
    }
}

/// Drop the databases of runs that are over, and say which, and which databases are no
/// run's and are left. What cannot be done is said and the worker goes on.
fn drop_stray_databases(runs: &Path) {
    match run_database::drop_strays(runs, run::environment) {
        Ok(swept) => {
            for name in &swept.dropped {
                println!("heph: worker: dropped the database {name}, left by a run that is over");
            }
            for name in &swept.left_alone {
                println!("heph: worker: the database {name} is no run's, and is left alone");
            }
        }
        Err(why) => eprintln!("heph: worker: could not look for databases left behind: {why}"),
    }
    // A contained run's database is a container and a network of Docker's, which a run that was
    // killed leaves running. What carries this runs directory's label and belongs to no run that
    // is going is removed.
    let going = run_database::held_runs(runs);
    for name in container_database::drop_strays(&container_database::owner_of(runs), &going) {
        println!("heph: worker: removed {name}, the database of a contained run that is over");
    }
}

/// Removes the database a contained run was given when this is dropped, however the run ended:
/// an executor that was killed could not remove it itself.
struct ContainedDatabase {
    run: String,
}

impl Drop for ContainedDatabase {
    fn drop(&mut self) {
        container_database::drop_run(&self.run);
    }
}

/// A name that is safe to make a directory of.
fn safe(text: &str) -> Option<&str> {
    let ok = !text.is_empty()
        && text != "."
        && text != ".."
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
    ok.then_some(text)
}

/// Make the directory a run is kept in, outside any project, and put the workload in it.
fn make_run_directory(claim: &Claim, options: &Options) -> Result<PathBuf, String> {
    let workload = &claim.workload;
    let id = safe(&claim.id).ok_or("its id is not one that can name a directory")?;
    let repository = format!(
        "{}-{}",
        safe(workload["repository"]["owner"].as_str().unwrap_or_default())
            .ok_or("it names no repository owner")?,
        safe(workload["repository"]["name"].as_str().unwrap_or_default())
            .ok_or("it names no repository")?
    );
    let ticket = safe(workload["ticket"]["number"].as_str().unwrap_or("0")).unwrap_or("0");

    let runs = run::runs_dir(options.runs_dir.as_deref())?;
    let directory = layout::run_directory(&runs, &repository, ticket, id);
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&directory)
        .map_err(|e| format!("could not make {}: {e}", directory.display()))?;
    let text = serde_json::to_string_pretty(workload).map_err(|e| e.to_string())?;
    let workload_file = directory.join("workload.json");
    std::fs::write(&workload_file, text + "\n")
        .map_err(|e| format!("could not write {}: {e}", workload_file.display()))?;
    Ok(directory)
}

/// Run one claimed workload and send what it says. The error is why it could not be run at all;
/// the control plane's lease on it then lapses.
fn serve(
    client: &Client,
    claim: &Claim,
    options: &Options,
    stop: &dyn Fn() -> bool,
) -> Result<(), String> {
    clear_checkouts(
        client,
        &run::runs_dir(options.runs_dir.as_deref())?,
        options.keep_runs_for,
        options.min_free,
    );
    let directory = make_run_directory(claim, options)?;
    // Held until this run ends, so that no sweep takes its processes for a finished run's.
    let _held = run_lock::hold(&directory)?;
    serve_in(client, claim, options, stop, &directory)
}

fn serve_in(
    client: &Client,
    claim: &Claim,
    options: &Options,
    stop: &dyn Fn() -> bool,
    directory: &Path,
) -> Result<(), String> {
    let offered = run::secret_files()?;
    let record = directory.join("record.json");
    let own = workspaces::clear_for_a_new_start(directory, &claim.id, &|line| println!("{line}"));
    let log = std::fs::File::create(directory.join("executor.log"))
        .map_err(|e| format!("could not make the executor's log: {e}"))?;

    let this_program = std::env::current_exe().ok();
    let executor = run::executor_path(
        options.executor.as_deref(),
        this_program.as_deref().and_then(Path::parent),
    );
    let database = keeping_the_lease(client, claim, || database_for(claim, directory))?;
    let mut command = executor_for(
        &executor,
        directory,
        &claim.id,
        offered,
        database.as_ref(),
        log,
        own,
    );
    command.args(options.containment.arguments());
    let mut child = command.spawn().map_err(|error| {
        format!(
            "could not start the executor ({}): {error}",
            executor.display()
        )
    })?;
    println!("workload {}: running", claim.id);
    let _contained_database =
        matches!(options.containment, Containment::Container(_)).then(|| ContainedDatabase {
            run: run_database::run_name(&claim.id),
        });

    let output = child.stdout.take().ok_or("the executor has no output")?;
    let lines = read_lines(output);
    let mut sending = Sending {
        client,
        claim,
        last_ok: Instant::now(),
        started: Instant::now(),
    };
    let followed = sending.follow(&mut child, &lines, stop);
    let gone = followed.gone;
    let status = child
        .wait()
        .map_err(|e| format!("waiting for the executor failed: {e}"))?;
    if let Some(why) = gone {
        println!(
            "workload {}: stopped, because {why}; nothing more is sent for it",
            claim.id
        );
        return Ok(());
    }

    let text = std::fs::read_to_string(&record);
    if followed.stopped_by_operator && !says_it_finished(text.as_deref().ok()) {
        // The operator stopped this machine's executor, so the work did not finish and the
        // ticket did not change. What the executor said while it stopped ("cancelled") is not
        // sent, because the control plane would end the workload for good on it.
        sending.give_back();
        return Ok(());
    }
    // A stop that came too late to matter: the run ended as it would have, and what was held
    // back while it stopped is sent after all.
    if !followed.held.is_empty() {
        let held: Vec<String> = followed
            .held
            .iter()
            .map(|line| sending.numbered(line))
            .collect();
        if let Delivered::Gone(why) =
            sending.deliver(|| client.events(&claim.id, &held).map(|_| ()))
        {
            println!(
                "workload {}: the events were not kept, because {why}",
                claim.id
            );
            return Ok(());
        }
    }
    let Ok(text) = text else {
        // Nothing is made up in its place: the control plane sees the lease lapse and decides
        // from the events what that means.
        return Err(format!(
            "the executor ended ({}) without a run record: {}",
            status
                .code()
                .map_or_else(|| "by a signal".to_owned(), |c| format!("code {c}")),
            tail(&directory.join("executor.log"))
        ));
    };
    let value: Value = serde_json::from_str(&text)
        .ok()
        .filter(Value::is_object)
        .ok_or("the run record is not a JSON object")?;
    match sending.deliver(|| client.record(&claim.id, &text)) {
        Delivered::Yes => {}
        Delivered::Gone(why) => {
            println!(
                "workload {}: the record was not kept, because {why}",
                claim.id
            );
            return Ok(());
        }
    }
    clean_up_after(&claim.id, &value, directory);
    Ok(())
}

/// Say how the run ended and keep or drop what it left, by how it ended.
fn clean_up_after(id: &str, value: &Value, directory: &Path) {
    let outcome = value["outcome"]
        .as_str()
        .unwrap_or("OUTCOME_UNSPECIFIED")
        .trim_start_matches("OUTCOME_")
        .to_lowercase();
    println!("workload {id}: {outcome}");
    let before = workspaces::workspace_size(directory);
    if outcome == "completed" {
        say_removed(workspaces::delete_completed(directory));
    }
    discard_build_output_of_an_unfinished_run(&outcome, directory);
    remember_what_was_freed(
        directory,
        before.saturating_sub(workspaces::workspace_size(directory)),
    );
    if let Some(warning) = workspaces::session_store_warning(directory) {
        eprintln!("heph: warning: {warning}");
    }
}

/// Keep what a run's removal freed, under the repository its directory is in, for the claims
/// that follow to leave room for.
fn remember_what_was_freed(directory: &Path, freed: u64) {
    let repository = directory
        .parent()
        .and_then(Path::file_name)
        .and_then(std::ffi::OsStr::to_str);
    if let (Some(runs), Some(repository)) = (layout::runs_above(directory), repository) {
        BuildSizes::in_runs(runs).record(repository, freed);
    }
}

/// Whether the workload in this directory is of a ticket a person had started again.
fn started_again(directory: &Path) -> bool {
    layout::stored_workload(directory)
        .is_some_and(|workload| workload["restart"].as_i64().is_some_and(|again| again > 0))
}

/// The change an earlier attempt left on this worker, said on the console when it is used or
/// when one was found and could not be.
fn earlier_change_of(directory: &Path, id: &str) -> Option<workspaces::Continuation> {
    match workspaces::earlier_change(directory, id) {
        Ok(Some(continued)) => {
            println!(
                "workload {id}: continuing the change attempt {} left",
                continued.attempt
            );
            Some(continued)
        }
        Ok(None) => {
            println!("workload {id}: no earlier change on this worker, starting from the base");
            None
        }
        Err(why) => {
            println!(
                "workload {id}: starting from the base, not from an earlier attempt's change: {why}"
            );
            None
        }
    }
}

/// A run that ended without completing keeps its source to be looked at, and drops its
/// build output, which is most of the disk and which nobody reads.
fn discard_build_output_of_an_unfinished_run(outcome: &str, directory: &Path) {
    if outcome != "completed" && outcome != "unspecified" {
        say_removed(workspaces::discard_unfinished(directory));
    }
}

/// Say what was removed, or what could not be.
fn say_removed(removed: Result<Option<String>, String>) {
    match removed {
        Ok(Some(said)) => println!("heph: worker: {said}"),
        Ok(None) => {}
        Err(warning) => eprintln!("heph: warning: {warning}"),
    }
}

/// Whether a run record says the run ended by itself, as any outcome but a cancellation.
fn says_it_finished(record: Option<&str>) -> bool {
    let outcome = record
        .and_then(|text| serde_json::from_str::<Value>(text).ok())
        .and_then(|value| value["outcome"].as_str().map(str::to_owned));
    outcome.is_some_and(|outcome| outcome != "OUTCOME_CANCELLED")
}

/// The executor's output a line at a time, on a thread of its own so that this one can notice a
/// stop, the end of a lease and the time for a heartbeat while the executor is quiet.
fn read_lines(output: std::process::ChildStdout) -> Receiver<String> {
    let (sender, lines) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(output).split(b'\n') {
            let Ok(bytes) = line else { break };
            if sender
                .send(String::from_utf8_lossy(&bytes).into_owned())
                .is_err()
            {
                break;
            }
        }
    });
    lines
}

/// The last few lines of a file, for saying what went wrong.
fn tail(path: &Path) -> String {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(8)..].join("\n")
}

/// How the following of one run ended.
struct Followed {
    /// Why the run was stopped when the control plane took the workload back.
    gone: Option<String>,
    /// Whether this program was told to stop, and so told the executor to.
    stopped_by_operator: bool,
    /// What the executor said after it was told to stop, not yet sent.
    held: Vec<String>,
}

enum Delivered {
    Yes,
    /// The control plane does not hold the workload for this machine any more, or will not
    /// take what is sent, or could not be reached for as long as a lease lasts. Why.
    Gone(String),
}

/// What is sent for one run, and how long it has been since anything was.
struct Sending<'a> {
    client: &'a Client,
    claim: &'a Claim,
    last_ok: Instant,
    started: Instant,
}

impl Sending<'_> {
    /// Read the executor's output until it ends, sending each event as it comes. A stop asked
    /// of this program is passed on once, to the executor, which says how it ended; and
    /// reading goes on until it has. What it says after that is held back and not sent, because
    /// a cancelled run would end the workload for good, when the operator's stop is only a
    /// reason to give the work back.
    fn follow(
        &mut self,
        child: &mut Child,
        lines: &Receiver<String>,
        stop: &dyn Fn() -> bool,
    ) -> Followed {
        let (client, claim) = (self.client, self.claim);
        let heartbeat_every = claim.heartbeat_every();
        let mut batch: Vec<String> = Vec::new();
        let mut told_to_stop = false;
        let mut gone: Option<(String, Instant)> = None;
        let mut killed = false;
        let mut held: Vec<String> = Vec::new();
        // Set by an answer that says a person cancelled the workload, and when the executor was
        // told to stop for it. Unlike the operator's stop, what the executor says is sent, so
        // the workload ends cancelled.
        let asked = Cell::new(false);
        let mut cancelling: Option<Instant> = None;
        loop {
            let mut ended = false;
            match lines.recv_timeout(LOOK) {
                Ok(line) => {
                    batch.push(line);
                    while batch.len() < MOST_EVENTS
                        && let Ok(line) = lines.try_recv()
                    {
                        batch.push(line);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => ended = true,
            }

            if gone.is_some() {
                // What it says now is not sent: the control plane does not hold the run.
                batch.clear();
            } else if told_to_stop {
                held.append(&mut batch);
                if self.last_ok.elapsed() >= heartbeat_every
                    && let Delivered::Gone(why) = self.deliver(|| {
                        client
                            .heartbeat(&claim.id)
                            .map(|yes| asked.set(asked.get() || yes))
                    })
                {
                    gone = Some((why, Instant::now()));
                    terminate(child);
                }
            } else if !batch.is_empty() {
                let numbered: Vec<String> =
                    batch.drain(..).map(|line| self.numbered(&line)).collect();
                for line in &numbered {
                    show(line, self.started);
                    note_limit(line);
                }
                if let Delivered::Gone(why) = self.deliver(|| {
                    client
                        .events(&claim.id, &numbered)
                        .map(|yes| asked.set(asked.get() || yes))
                }) {
                    gone = Some((why, Instant::now()));
                    terminate(child);
                }
            } else if self.last_ok.elapsed() >= heartbeat_every
                && let Delivered::Gone(why) = self.deliver(|| {
                    client
                        .heartbeat(&claim.id)
                        .map(|yes| asked.set(asked.get() || yes))
                })
            {
                gone = Some((why, Instant::now()));
                terminate(child);
            }

            if stop() && !told_to_stop && gone.is_none() {
                told_to_stop = true;
                println!("stopping: telling the executor to stop what it is running…");
                terminate(child);
            }
            if asked.get() && cancelling.is_none() && !told_to_stop && gone.is_none() {
                cancelling = Some(Instant::now());
                println!("cancelled: telling the executor to stop what it is running…");
                terminate(child);
            }
            if let Some(since) = cancelling
                && !killed
                && since.elapsed() >= GRACE
            {
                killed = true;
                let _ = child.kill();
            }
            if let Some((_, since)) = &gone
                && !killed
                && since.elapsed() >= GRACE
            {
                killed = true;
                let _ = child.kill();
            }
            if ended {
                return Followed {
                    gone: gone.map(|(why, _)| why),
                    stopped_by_operator: told_to_stop,
                    held,
                };
            }
        }
    }

    /// Tell the control plane the workload is given back, and say so.
    fn give_back(&mut self) {
        let (client, claim) = (self.client, self.claim);
        match self.deliver(|| client.release(&claim.id)) {
            Delivered::Yes => println!("workload {}: stopped, given back", claim.id),
            Delivered::Gone(why) => println!(
                "workload {}: not given back, because {why}; its lease lapses",
                claim.id
            ),
        }
    }

    /// Make a request that belongs to the run, again and again while the control plane cannot
    /// be reached, for as long as a lease lasts.
    fn deliver(&mut self, request: impl Fn() -> Result<(), Failure>) -> Delivered {
        let mut failures: u32 = 0;
        loop {
            match request() {
                Ok(()) => {
                    self.last_ok = Instant::now();
                    return Delivered::Yes;
                }
                Err(Failure::Trouble(why)) => {
                    if self.last_ok.elapsed() >= self.claim.lease {
                        return Delivered::Gone(format!(
                            "the control plane could not be reached for as long as a lease lasts ({why})"
                        ));
                    }
                    failures = failures.saturating_add(1);
                    std::thread::sleep(backoff(failures, BACKOFF_FIRST, BACKOFF_IN_A_RUN));
                }
                Err(other) => return Delivered::Gone(other.to_string()),
            }
        }
    }

    /// The line as the control plane is to keep it: the executor numbers its events from 1, and
    /// a workload that was put back goes on from where the lost run left off.
    fn numbered(&self, line: &str) -> String {
        let offset = self.claim.next_sequence - 1;
        if offset == 0 {
            return line.to_owned();
        }
        let Ok(mut event) = serde_json::from_str::<Value>(line) else {
            return line.to_owned();
        };
        let sequence = match &event["sequence"] {
            Value::String(text) => text.parse::<u64>().ok(),
            number => number.as_u64(),
        };
        let Some(sequence) = sequence else {
            return line.to_owned();
        };
        // The contract's JSON mapping writes a 64-bit number as a string.
        event["sequence"] = Value::String((sequence + offset).to_string());
        event.to_string()
    }
}

/// Tell the executor to stop what it started, once. It says how it ended and exits.
fn terminate(child: &Child) {
    if let Some(pid) = i32::try_from(child.id()).ok().and_then(Pid::from_raw) {
        let _ = kill_process(pid, Signal::TERM);
    }
}

/// Show the event, as `heph run` does.
fn show(line: &str, started: Instant) {
    if let Some(shown) = serde_json::from_str::<Value>(line)
        .ok()
        .and_then(|event| run::render(&event))
    {
        let seconds = started.elapsed().as_secs();
        println!("[{:02}:{:02}] {shown}", seconds / 60, seconds % 60);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt as _;

    /// A run directory with a source file, a record and every kind of build output.
    fn run_with_build_output(name: &str) -> PathBuf {
        let run = std::env::temp_dir().join(format!("heph-worker-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&run);
        std::fs::create_dir_all(run.join("work/repo/src")).expect("directories");
        std::fs::write(run.join("work/repo/src/main.rs"), "source").expect("source");
        std::fs::write(run.join("record.json"), "{}").expect("record");
        for built in [
            "repo/target",
            "repo/_build",
            "repo/deps",
            "repo/node_modules",
            ".tool-home",
        ] {
            std::fs::create_dir_all(run.join("work").join(built)).expect("build output");
            std::fs::write(run.join("work").join(built).join("object"), "built").expect("file");
        }
        run
    }

    #[test]
    fn a_run_that_ended_without_completing_loses_its_build_output_and_keeps_the_rest() {
        for outcome in ["failed", "timed_out", "blocked"] {
            let run = run_with_build_output(&format!("discard-{outcome}"));
            discard_build_output_of_an_unfinished_run(outcome, &run);
            assert!(
                run.join("work/repo/src/main.rs").is_file(),
                "{outcome}: source"
            );
            assert!(run.join("record.json").is_file(), "{outcome}: record");
            for built in [
                "repo/target",
                "repo/_build",
                "repo/deps",
                "repo/node_modules",
                ".tool-home",
            ] {
                assert!(!run.join("work").join(built).exists(), "{outcome}: {built}");
            }
            let _ = std::fs::remove_dir_all(&run);
        }
    }

    #[test]
    fn a_tracked_directory_named_like_build_output_is_source_and_survives() {
        let git = |run: &Path, args: &[&str]| {
            let status = std::process::Command::new("git")
                .arg("-C")
                .arg(run.join("work/repo"))
                .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
                .args(args)
                .status()
                .expect("git");
            assert!(status.success(), "git {args:?}");
        };
        let run = run_with_build_output("tracked");
        let repo = run.join("work/repo");
        std::fs::create_dir_all(repo.join("src/deps/target")).expect("tracked directory");
        std::fs::write(repo.join("src/deps/lib.rs"), "source").expect("tracked file");
        std::fs::write(repo.join("src/deps/target/junk"), "built").expect("untracked");
        git(&run, &["init", "-q"]);
        git(&run, &["add", "src/deps/lib.rs"]);
        git(&run, &["commit", "-q", "-m", "source"]);

        discard_build_output_of_an_unfinished_run("failed", &run);

        assert!(repo.join("src/deps/lib.rs").is_file(), "tracked deps");
        assert!(!repo.join("src/deps/target").exists(), "untracked target");
        assert!(!repo.join("target").exists(), "untracked top target");
        assert!(!run.join("work/.tool-home").exists(), "tool home");
        let _ = std::fs::remove_dir_all(&run);
    }

    #[test]
    fn a_run_that_completed_or_said_nothing_keeps_its_build_output() {
        for outcome in ["completed", "unspecified"] {
            let run = run_with_build_output(&format!("keep-{outcome}"));
            discard_build_output_of_an_unfinished_run(outcome, &run);
            for built in [
                "repo/target",
                "repo/_build",
                "repo/deps",
                "repo/node_modules",
                ".tool-home",
            ] {
                assert!(run.join("work").join(built).is_dir(), "{outcome}: {built}");
            }
            let _ = std::fs::remove_dir_all(&run);
        }
    }

    fn file(name: &str, mode: u32, text: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("heph-worker-{name}-{}", std::process::id()));
        std::fs::write(&path, text).expect("a file");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).expect("chmod");
        path
    }

    /// Start `sleep` with `directory` as its working directory.
    fn sleeper(directory: &Path) -> Child {
        std::process::Command::new("sleep")
            .arg("100")
            .current_dir(directory)
            .spawn()
            .expect("sleep")
    }

    fn ended_within_five_seconds(child: &mut Child) -> bool {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if child.try_wait().expect("wait").is_some() {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn options_for(runs: &Path) -> Options {
        Options {
            control_plane: String::new(),
            runs_dir: Some(runs.to_path_buf()),
            executor: None,
            workloads: 1,
            keep_runs_for: Duration::from_hours(168),
            min_free: 0,
            containment: Containment::default(),
        }
    }

    fn said(free: u64, floor: u64, refusing: &mut bool) -> (bool, String) {
        let mut log = Vec::new();
        let room = has_room(
            &|| Ok(free),
            Need::floor(floor),
            refusing,
            &mut log,
            &|_, _, _| {},
        );
        (room, String::from_utf8(log).expect("utf8"))
    }

    // The free-space reading is stubbed here: this shows the decision and the log line.
    #[test]
    fn a_claim_is_refused_under_the_floor_and_taken_at_or_above_it_and_the_line_names_both_numbers()
    {
        let mut refusing = false;
        let (room, line) = said(4_999, 5_000, &mut refusing);
        assert!(!room);
        assert!(line.contains("4999") && line.contains("5000"), "{line}");
        let (room, line) = said(4_999, 5_000, &mut refusing);
        assert!(!room && line.is_empty(), "said once: {line}");
        let (room, line) = said(5_000, 5_000, &mut refusing);
        assert!(room);
        assert!(line.contains("claiming again"), "{line}");
        let (room, line) = said(9_000, 5_000, &mut refusing);
        assert!(room && line.is_empty());
    }

    #[test]
    fn the_control_plane_is_told_when_the_worker_starts_and_stops_refusing_and_not_in_between() {
        let told = std::cell::RefCell::new(Vec::new());
        let tell =
            |refusing: bool, free: u64, floor: u64| told.borrow_mut().push((refusing, free, floor));
        let mut refusing = false;
        let mut log = Vec::new();
        for free in [9_000_u64, 4_999, 4_000, 4_999, 5_000, 9_000] {
            has_room(
                &|| Ok(free),
                Need::floor(5_000),
                &mut refusing,
                &mut log,
                &tell,
            );
        }

        assert_eq!(
            *told.borrow(),
            vec![(true, 4_999, 5_000), (false, 5_000, 5_000)]
        );
    }

    // A claim server on this machine that answers "no work" and counts the claims it was
    // asked for.
    fn counting_server() -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        use std::io::{Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let address = format!("http://{}", listener.local_addr().expect("address"));
        let count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = count.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut buffer = [0_u8; 4096];
                let _ = stream.read(&mut buffer);
                // Only claims are counted: a notice about the disk is not a ask for work.
                if String::from_utf8_lossy(&buffer).contains("/worker/claim") {
                    seen.fetch_add(1, Ordering::SeqCst);
                }
                let _ = stream.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n");
            }
        });
        (address, count)
    }

    fn flags(image: Option<&str>, network: Option<&str>, uncontained: bool) -> ContainmentFlags {
        ContainmentFlags {
            image: image.map(str::to_owned),
            network: network.map(str::to_owned),
            proxy: None,
            open_network: false,
            uncontained,
        }
    }

    #[test]
    fn flags_that_say_opposite_things_or_a_network_with_no_image_are_not_a_containment() {
        let both = Containment::from_flags(&flags(Some("img"), None, true));
        assert!(both.is_err_and(|e| e.contains("opposite things")));
        for uncontained in [false, true] {
            let alone = Containment::from_flags(&flags(None, Some("net"), uncontained));
            assert!(
                alone.is_err_and(|e| e.contains("go with --container IMAGE")),
                "uncontained {uncontained}"
            );
        }
        let open = ContainmentFlags {
            open_network: true,
            ..ContainmentFlags::default()
        };
        assert!(Containment::from_flags(&open).is_err());
    }

    #[test]
    fn what_the_flags_say_is_what_the_executor_is_given() {
        assert_eq!(
            Containment::from_flags(&ContainmentFlags::default()),
            Ok(Containment::Required)
        );
        assert_eq!(Containment::Required.arguments(), ["--require-container"]);
        assert_eq!(
            Containment::from_flags(&flags(None, None, true)),
            Ok(Containment::Uncontained)
        );
        assert_eq!(Containment::Uncontained.arguments(), Vec::<String>::new());
        let container = Containment::from_flags(&ContainmentFlags {
            image: Some("img".to_owned()),
            network: Some("net".to_owned()),
            proxy: Some("px".to_owned()),
            open_network: true,
            uncontained: false,
        })
        .expect("a container");
        assert_eq!(
            container.arguments(),
            [
                "--container",
                "img",
                "--container-network",
                "net",
                "--container-proxy",
                "px",
                "--container-open-network",
                "--require-container"
            ]
        );
        assert!(container.start_up_line().contains("image img"));
    }

    // The free-space reading is stubbed; the slot, the claim and the server are real.
    #[test]
    fn a_slot_asks_for_no_work_under_the_floor_and_asks_at_or_above_it() {
        let runs = std::env::temp_dir().join(format!("heph-slot-room-{}", std::process::id()));
        std::fs::create_dir_all(&runs).expect("runs");
        for (free, floor, asks) in [(4_999_u64, 5_000_u64, false), (5_000, 5_000, true)] {
            let (address, count) = counting_server();
            let client = Client::new(&address, Token::new("t".to_owned())).expect("client");
            let mut options = options_for(&runs);
            options.min_free = floor;
            let began = Instant::now();
            // A slot that asks is let go as soon as it has, however slow the machine is; one that
            // must not ask is given a stretch of time in which it could have.
            let stop = || {
                if asks {
                    count.load(Ordering::SeqCst) > 0 || began.elapsed() > Duration::from_secs(20)
                } else {
                    began.elapsed() > Duration::from_millis(600)
                }
            };
            let mut log = Vec::new();
            slot_reading(
                &client,
                &options,
                1,
                &AtomicUsize::new(0),
                &stop,
                &|| Ok(free),
                &mut log,
            )
            .expect("slot");
            let asked = count.load(Ordering::SeqCst);
            let said = String::from_utf8(log).expect("utf8");
            assert_eq!(asked > 0, asks, "free {free}, floor {floor}: asked {asked}");
            if asks {
                assert!(said.is_empty(), "{said}");
            } else {
                assert!(
                    said.contains("4999") && said.contains("5000") && said.contains("not claiming"),
                    "{said}"
                );
            }
        }
        let _ = std::fs::remove_dir_all(&runs);
    }

    const GB: u64 = 1_000_000_000;

    fn need_of(per_run_gb: u64, in_flight: usize) -> Need {
        Need {
            floor: 5 * GB,
            per_run: per_run_gb * GB,
            in_flight,
        }
    }

    #[test]
    fn with_30_gb_free_a_recorded_20_gb_build_and_one_run_in_flight_a_second_claim_is_refused_and_the_line_names_the_three_figures()
     {
        let mut refusing = false;
        let mut log = Vec::new();
        let room = has_room(
            &|| Ok(30 * GB),
            need_of(20, 1),
            &mut refusing,
            &mut log,
            &|_, _, _| {},
        );
        let line = String::from_utf8(log).expect("utf8");
        assert!(!room, "{line}");
        // Free, needed (5 + 20 x 2), and the size of a run.
        for figure in ["30000000000", "45000000000", "20000000000"] {
            assert!(line.contains(figure), "{figure} in {line}");
        }
        assert!(line.contains("not claiming"), "{line}");
    }

    #[test]
    fn a_refusal_made_on_recorded_sizes_names_the_file_that_holds_them_so_a_stale_one_can_be_forgotten()
     {
        let mut refusing = false;
        let mut log = Vec::new();
        let room = has_room(
            &|| Ok(30 * GB),
            need_of(20, 1),
            &mut refusing,
            &mut log,
            &|_, _, _| {},
        );
        let line = String::from_utf8(log).expect("utf8");
        assert!(!room, "{line}");
        assert!(line.contains(".build-sizes.json"), "{line}");
        assert!(line.contains("delete"), "{line}");
    }

    #[test]
    fn a_refusal_on_the_floor_alone_does_not_point_at_a_file_of_sizes() {
        let mut refusing = false;
        let mut log = Vec::new();
        let room = has_room(
            &|| Ok(4 * GB),
            Need::floor(5 * GB),
            &mut refusing,
            &mut log,
            &|_, _, _| {},
        );
        let line = String::from_utf8(log).expect("utf8");
        assert!(!room, "{line}");
        assert!(!line.contains(".build-sizes.json"), "{line}");
    }

    #[test]
    fn with_60_gb_free_the_same_claim_is_taken() {
        let mut refusing = false;
        let mut log = Vec::new();
        let room = has_room(
            &|| Ok(60 * GB),
            need_of(20, 1),
            &mut refusing,
            &mut log,
            &|_, _, _| {},
        );
        assert!(room);
        assert_eq!(log, Vec::<u8>::new());
    }

    #[test]
    fn a_worker_that_has_never_seen_a_run_needs_only_the_fixed_floor() {
        let mut refusing = false;
        let mut log = Vec::new();
        let never = need_of(0, 3);
        assert!(has_room(
            &|| Ok(5 * GB),
            never,
            &mut refusing,
            &mut log,
            &|_, _, _| {}
        ));
        assert!(!has_room(
            &|| Ok(5 * GB - 1),
            never,
            &mut refusing,
            &mut log,
            &|_, _, _| {}
        ));
        assert_eq!(never.bytes(), 5 * GB);
    }

    #[test]
    fn the_control_plane_is_told_the_bytes_needed_as_the_floor_that_applied() {
        let told = std::cell::RefCell::new(Vec::new());
        let tell =
            |refusing: bool, free: u64, floor: u64| told.borrow_mut().push((refusing, free, floor));
        let mut refusing = false;
        let mut log = Vec::new();
        has_room(
            &|| Ok(30 * GB),
            need_of(20, 1),
            &mut refusing,
            &mut log,
            &tell,
        );
        assert_eq!(*told.borrow(), vec![(true, 30 * GB, 45 * GB)]);
    }

    // The sizes are planted in the runs directory, as a worker that removed them earlier left
    // them; the worker is not asked to restart because a new BuildSizes reads the same file.
    #[test]
    fn a_slot_refuses_the_claim_that_the_recorded_build_and_the_run_in_flight_say_will_not_fit() {
        for (free_gb, asks) in [(30_u64, false), (60, true)] {
            let runs = std::env::temp_dir()
                .join(format!("heph-slot-fits-{}-{free_gb}", std::process::id()));
            let _ = std::fs::remove_dir_all(&runs);
            std::fs::create_dir_all(&runs).expect("runs");
            crate::build_sizes::BuildSizes::in_runs(&runs).record("o-big", 20 * GB);
            let (address, count) = counting_server();
            let client = Client::new(&address, Token::new("t".to_owned())).expect("client");
            let mut options = options_for(&runs);
            options.min_free = 5 * GB;
            let began = Instant::now();
            let stop = || {
                if asks {
                    count.load(Ordering::SeqCst) > 0 || began.elapsed() > Duration::from_secs(20)
                } else {
                    began.elapsed() > Duration::from_millis(600)
                }
            };
            let mut log = Vec::new();
            let one_in_flight = AtomicUsize::new(1);
            slot_reading(
                &client,
                &options,
                2,
                &one_in_flight,
                &stop,
                &|| Ok(free_gb * GB),
                &mut log,
            )
            .expect("slot");
            let said = String::from_utf8(log).expect("utf8");
            assert_eq!(
                count.load(Ordering::SeqCst) > 0,
                asks,
                "{free_gb} GB: {said}"
            );
            if !asks {
                assert!(
                    said.contains("45000000000") && said.contains("20000000000"),
                    "{said}"
                );
            }
            let _ = std::fs::remove_dir_all(&runs);
        }
    }

    #[test]
    fn a_free_space_reading_that_fails_does_not_stop_work() {
        let mut refusing = false;
        let mut log = Vec::new();
        assert!(has_room(
            &|| Err("boom".to_owned()),
            Need::floor(5),
            &mut refusing,
            &mut log,
            &|_, _, _| {}
        ));
        assert!(String::from_utf8(log).expect("utf8").contains("boom"));
    }

    // Not stubbed: reads this machine's filesystem.
    #[test]
    fn the_real_free_space_reading_is_above_zero_and_a_floor_above_it_refuses() {
        let here = std::env::temp_dir().join("heph-not-made-yet").join("runs");
        let free = free_bytes(&here).expect("read");
        assert!(free > 0);
        let mut refusing = false;
        let mut log = Vec::new();
        assert!(!has_room(
            &|| free_bytes(&here),
            Need::floor(u64::MAX),
            &mut refusing,
            &mut log,
            &|_, _, _| {}
        ));
        assert!(has_room(
            &|| free_bytes(&here),
            Need::floor(1),
            &mut refusing,
            &mut log,
            &|_, _, _| {}
        ));
    }

    #[test]
    fn the_floor_is_the_flag_else_the_variable_else_five_gigabytes() {
        assert_eq!(min_free_from(None, None), Ok(5_000_000_000));
        assert_eq!(min_free_from(None, Some("2")), Ok(2_000_000_000));
        assert_eq!(min_free_from(Some("1"), Some("2")), Ok(1_000_000_000));
        assert!(min_free_from(Some("x"), None).is_err());
    }

    #[test]
    fn a_process_left_by_a_finished_run_is_stopped_and_one_in_a_run_another_worker_holds_is_not() {
        let runs = std::env::temp_dir().join(format!("heph-sweep-{}", std::process::id()));
        let finished = runs.join("owner-repo").join("1-finished");
        let live = runs.join("owner-repo").join("2-live");
        std::fs::create_dir_all(finished.join("work")).expect("a directory");
        std::fs::create_dir_all(&live).expect("a directory");
        // The finished run's holder let go; the live run's holder is another worker, which
        // takes its own lock on the file just as a worker in another process does.
        drop(run_lock::hold(&finished).expect("held"));
        // A test beside this one may be between fork and exec, a child that holds the lock's
        // open file for that moment, so the release is waited for.
        let deadline = Instant::now() + Duration::from_secs(10);
        while run_lock::is_held(&finished) {
            assert!(Instant::now() < deadline, "the finished run stays held");
            std::thread::sleep(Duration::from_millis(10));
        }
        let other_workers_hold = run_lock::hold(&live).expect("held");
        let mut left = sleeper(&finished.join("work"));
        let left_id = left.id();
        let mut kept = sleeper(&live);

        let mut said = Vec::new();
        stop_what_finished_runs_left_logging(&options_for(&runs), &mut said);
        let said = String::from_utf8_lossy(&said).into_owned();

        let left_stopped = ended_within_five_seconds(&mut left);
        let kept_alive = kept.try_wait().expect("wait").is_none();
        drop(other_workers_hold);
        let _ = kept.kill();
        let _ = left.kill();
        let _ = std::fs::remove_dir_all(&runs);
        assert!(left_stopped, "the finished run's process was left");
        assert!(
            said.contains(&format!("stopping process {left_id}"))
                && said.contains("nobody holds the run")
                && said.contains("1-finished"),
            "the stop was not logged with its run and reason: {said}"
        );
        assert!(
            !said.contains("2-live"),
            "the live run was logged as stopped: {said}"
        );
        assert!(
            kept_alive,
            "the other worker's live run's process was stopped"
        );
    }

    #[test]
    fn a_process_left_by_a_killed_worker_is_stopped() {
        use std::io::{BufRead as _, BufReader};
        use std::process::Stdio;

        let runs = std::env::temp_dir().join(format!("heph-killed-{}", std::process::id()));
        let died = runs.join("owner-repo").join("3-died");
        std::fs::create_dir_all(&died).expect("a directory");
        // A real process, apart from this one, takes the lock: this test binary run again
        // on the helper below, which holds the directory until it is killed.
        let mut holder = std::process::Command::new(std::env::current_exe().expect("exe"))
            .args([
                "--exact",
                "worker::tests::lock_holder_for_another_test",
                "--nocapture",
            ])
            .env("HEPH_TEST_HOLD", &died)
            .stdout(Stdio::piped())
            .spawn()
            .expect("the holder");
        let lines = BufReader::new(holder.stdout.take().expect("stdout")).lines();
        let held = lines
            .map_while(Result::ok)
            .any(|line| line.contains("holding-the-run-directory"));
        let mut left = sleeper(&died);
        let left_id = left.id();

        let spared = held && {
            stop_what_finished_runs_left(&options_for(&runs));
            std::thread::sleep(Duration::from_millis(500));
            left.try_wait().expect("wait").is_none()
        };
        holder.kill().expect("SIGKILL the holder");
        let _ = holder.wait();
        let mut said = Vec::new();
        stop_what_finished_runs_left_logging(&options_for(&runs), &mut said);
        let said = String::from_utf8_lossy(&said).into_owned();

        let left_stopped = ended_within_five_seconds(&mut left);
        let _ = left.kill();
        let _ = std::fs::remove_dir_all(&runs);
        assert!(held, "the holder never took the lock");
        assert!(spared, "the sweep stopped a process while its worker lived");
        assert!(left_stopped, "the killed worker's process was left");
        assert!(
            said.contains(&format!("stopping process {left_id}"))
                && said.contains("nobody holds the run")
                && said.contains("3-died"),
            "the stop was not logged with its run and reason: {said}"
        );
    }

    /// Not a test of its own: the process the one above starts and kills. Run alone it does
    /// nothing, as the variable is not set.
    #[test]
    fn lock_holder_for_another_test() {
        let Some(directory) = std::env::var_os("HEPH_TEST_HOLD") else {
            return;
        };
        let _held = run_lock::hold(Path::new(&directory)).expect("held");
        println!("holding-the-run-directory");
        std::thread::sleep(Duration::from_secs(120));
    }

    #[test]
    fn the_token_is_the_variable_else_the_named_file_else_the_default_file() {
        let named = file("named", 0o600, "hdt_from-file\n");
        let default = file("default", 0o600, "hdt_default\n");
        let shown = |token: Result<Token, String>| format!("{token:?}");
        assert!(
            token_from(Some("hdt_v".into()), None, Some(default.clone()))
                .expect("a token")
                .is_in("hdt_v")
        );
        assert!(
            token_from(
                None,
                Some(named.display().to_string()),
                Some(default.clone())
            )
            .expect("a token")
            .is_in("hdt_from-file")
        );
        assert!(
            token_from(None, None, Some(default.clone()))
                .expect("a token")
                .is_in("hdt_default")
        );
        assert!(!shown(token_from(None, None, Some(default))).contains("hdt_default"));
    }

    #[test]
    fn two_ways_of_giving_the_token_are_an_error_and_none_says_where_to_put_it() {
        let error = token_from(Some("a".into()), Some("/x".into()), None).expect_err("both");
        assert!(error.contains("give one"), "{error}");
        let error =
            token_from(None, None, Some(PathBuf::from("/nowhere/worker-token"))).expect_err("none");
        assert!(error.contains("/nowhere/worker-token"), "{error}");
        assert!(error.contains("mode 600"), "{error}");
    }

    #[test]
    fn a_token_file_others_can_read_or_that_is_empty_is_refused_without_showing_it() {
        let open = file("open", 0o644, "hdt_the-secret\n");
        let error = token_from(None, Some(open.display().to_string()), None).expect_err("open");
        assert!(error.contains("chmod 600"), "{error}");
        assert!(!error.contains("hdt_the-secret"), "{error}");
        let empty = file("empty", 0o600, "\n");
        let error = token_from(None, Some(empty.display().to_string()), None).expect_err("empty");
        assert!(error.contains("is empty"), "{error}");
    }

    #[test]
    fn a_wait_doubles_to_a_cap_and_is_never_less_than_half_of_it() {
        let first = Duration::from_secs(1);
        let longest = Duration::from_secs(60);
        for _ in 0..200 {
            for (failures, whole) in [(1, 1), (2, 2), (3, 4), (6, 32), (7, 60), (40, 60)] {
                let wait = backoff(failures, first, longest);
                let whole = Duration::from_secs(whole);
                assert!(wait >= whole / 2 && wait <= whole, "{failures}: {wait:?}");
            }
        }
        let varied: std::collections::BTreeSet<u128> = (0..50)
            .map(|_| backoff(5, first, longest).as_micros())
            .collect();
        assert!(varied.len() > 1, "the wait is the same every time");
    }

    #[test]
    fn workloads_default_to_one_and_the_flag_wins_over_the_variable() {
        assert_eq!(workloads_from(None, None), Ok(1));
        assert_eq!(workloads_from(None, Some("3")), Ok(3));
        assert_eq!(workloads_from(Some("2"), Some("3")), Ok(2));
        assert_eq!(workloads_from(Some("64"), None), Ok(64));
    }

    #[test]
    fn zero_workloads_is_refused_and_says_so() {
        let error = workloads_from(Some("0"), None).expect_err("zero");
        assert!(
            error.contains("at least one") && error.contains("--workloads"),
            "{error}"
        );
    }

    #[test]
    fn workloads_above_the_ceiling_are_refused_and_say_so() {
        let error = workloads_from(Some("65"), None).expect_err("too many");
        assert!(
            error.contains("above the most") && error.contains("64"),
            "{error}"
        );
        let error = workloads_from(None, Some("640")).expect_err("too many");
        assert!(error.contains(WORKLOADS_VARIABLE), "{error}");
        assert!(workloads_from(Some("many"), None).is_err());
        assert!(workloads_from(Some("-1"), None).is_err());
    }

    #[test]
    fn only_plain_names_make_a_directory() {
        assert_eq!(safe("0d7a1c3e-6f2b"), Some("0d7a1c3e-6f2b"));
        assert_eq!(safe(".."), None);
        assert_eq!(safe("a/b"), None);
        assert_eq!(safe(""), None);
    }

    fn arguments(command: &std::process::Command) -> Vec<String> {
        command
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    }

    fn command_for(directory: &Path, id: &str) -> std::process::Command {
        let continued = earlier_change_of(directory, id);
        run::executor_command(
            Path::new("executor"),
            &directory.join("workload.json"),
            &directory.join("work"),
            &directory.join("record.json"),
            Vec::new(),
            continued.as_ref(),
        )
    }

    #[test]
    fn a_second_workload_on_the_same_worker_is_given_the_earlier_change_to_the_executor() {
        let dir = workspaces::tests::Scratch::new("worker-same");
        let (later, _, _) = workspaces::tests::earlier_run(&dir, "OUTCOME_FAILED");
        let id = &workspaces::tests::LATER[4..];

        let args = arguments(&command_for(&later, id));

        let at = args
            .iter()
            .position(|a| a == "--continue-patch")
            .expect("a patch");
        assert!(Path::new(&args[at + 1]).is_file());
        let at = args
            .iter()
            .position(|a| a == "--continued-attempt")
            .expect("an attempt");
        assert_eq!(args[at + 1], workspaces::tests::EARLIER[4..]);
    }
}
