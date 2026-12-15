//! `heph load -- COMMAND`: run a command under artificial CPU load that has fixed bounds, so a
//! change can be shown under load without an agent writing its own loops and leaving them
//! running.
//!
//! The bounds are the helper's and not the caller's: a load lasts at most two minutes and a run
//! has at most five minutes of it; it uses at most half the cores, niced to the lowest priority;
//! none is started on a machine whose one-minute load average is already above its cores; and the
//! load lives and dies with the command it was started for. What each load did is appended to a
//! ledger, one JSON object a line, which the run's record and description are made from.

use std::fs::OpenOptions;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// The longest one load lasts.
const MOST_SECONDS: u64 = 120;
/// The most load a run has, in all.
const MOST_TOTAL_SECONDS: u64 = 300;
/// How long after its duration a burner ends itself, if the helper did not end it.
const SELF_END_AFTER: u64 = 10;
/// The ledger a run's loads are noted in, when the caller gives none.
const DEFAULT_LEDGER: &str = ".heph-load.jsonl";

/// What one load did, as the helper notes it in the ledger and the run's record is made from it.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Note {
    pub command: String,
    pub loops: u32,
    pub seconds: f64,
    pub load_before: Option<f64>,
    pub load_after: Option<f64>,
    /// Why no load was given, when none was.
    pub refused: Option<String>,
}

/// Every load a ledger holds, oldest first. A line that is not a note is passed over.
#[must_use]
pub fn notes(ledger: &Path) -> Vec<Note> {
    std::fs::read_to_string(ledger)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

/// What `heph load` does with a command line, which is its own arguments after `load`.
#[must_use]
pub fn run(arguments: &[&str]) -> ExitCode {
    match arguments {
        ["--burn", seconds] => burn(seconds),
        ["--", command @ ..] if !command.is_empty() => load_and_run(command),
        _ => {
            eprintln!("heph: load: expected 'load -- COMMAND [ARGUMENT...]'");
            ExitCode::from(2)
        }
    }
}

/// The version this build reports, compiled in from the environment when a release is built.
const VERSION: &str = match option_env!("HEPHAESTIUM_VERSION") {
    Some(version) if !version.is_empty() => version,
    _ => "0.0.0-dev",
};

/// What the load helper on its own does with a command line, which is all of it: `load` and what
/// follows, or its version. It is the one thing a worker image holds of `heph`, under that name, so
/// that `heph load -- COMMAND` is true in a container and `heph worker`, `heph run` and every other
/// command are not there to be run. Anything else is refused before anything is started.
#[must_use]
pub fn front(arguments: &[&str]) -> ExitCode {
    match arguments {
        ["--version" | "-V"] => {
            println!("heph-load {VERSION}");
            ExitCode::SUCCESS
        }
        ["load", rest @ ..] => run(rest),
        _ => {
            eprintln!(
                "heph: this is the load helper and it does nothing but 'load -- COMMAND [ARGUMENT...]'"
            );
            ExitCode::from(2)
        }
    }
}

fn load_and_run(command: &[&str]) -> ExitCode {
    let cores = cores();
    let before = load_average();
    let ledger = std::env::var("HEPH_LOAD_LEDGER")
        .map_or_else(|_| PathBuf::from(DEFAULT_LEDGER), PathBuf::from);
    let spent = seconds_spent(&ledger);
    let wanted = std::env::var("HEPH_LOAD_SECONDS")
        .ok()
        .and_then(|text| text.parse::<u64>().ok())
        .map_or(MOST_SECONDS, |seconds| seconds.min(MOST_SECONDS));

    let Plan {
        loops,
        seconds,
        refused,
    } = plan(cores, before, spent, wanted);
    if let Some(reason) = &refused {
        eprintln!("heph: load: {reason}; the command runs without it");
    }

    let started = Instant::now();
    let mut burners = start_burners(loops, seconds);
    let mut child = match Command::new(command[0]).args(&command[1..]).spawn() {
        Ok(child) => child,
        Err(error) => {
            eprintln!("heph: load: could not run {}: {error}", command[0]);
            stop(&mut burners);
            return ExitCode::from(127);
        }
    };

    // The load ends at its duration whatever the command does, and with the command.
    let limit = Duration::from_secs(seconds);
    let mut stopped = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {}
            Err(error) => {
                // A command that could not be waited for did not succeed: it is not reported as
                // having.
                eprintln!("heph: load: waiting for the command failed: {error}");
                break None;
            }
        }
        if !stopped && started.elapsed() >= limit {
            stop(&mut burners);
            stopped = true;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    stop(&mut burners);
    let lasted = if loops == 0 {
        0.0
    } else {
        started.elapsed().min(limit).as_secs_f64()
    };

    note(
        &ledger,
        &Note {
            command: command.join(" "),
            loops: u32::try_from(loops).unwrap_or(u32::MAX),
            seconds: (lasted * 100.0).round() / 100.0,
            load_before: before,
            load_after: load_average(),
            refused,
        },
    );
    ExitCode::from(
        status
            .and_then(|status| status.code())
            .map_or(1, |code| u8::try_from(code).unwrap_or(1)),
    )
}

/// How many loops, for how long, and why none when none.
#[derive(Debug, PartialEq, Eq)]
struct Plan {
    loops: usize,
    seconds: u64,
    refused: Option<String>,
}

impl Plan {
    fn none(why: String) -> Self {
        Self {
            loops: 0,
            seconds: 0,
            refused: Some(why),
        }
    }
}

/// How much load, from what the machine is and what the run has had.
fn plan(cores: usize, load_average: Option<f64>, spent: u64, wanted: u64) -> Plan {
    let left = MOST_TOTAL_SECONDS.saturating_sub(spent);
    let loops = cores / 2;
    if left == 0 {
        return Plan::none("this run has had its 5 minutes of load".to_owned());
    }
    if loops == 0 {
        return Plan::none(format!("{cores} core is too few to load by half"));
    }
    if let Some(average) = load_average
        && average > f64::from(u32::try_from(cores).unwrap_or(u32::MAX))
    {
        return Plan::none(format!(
            "the machine is already loaded (load average {average}, on {cores} cores), so none is added and that figure is what was measured"
        ));
    }
    Plan {
        loops,
        seconds: wanted.min(left),
        refused: None,
    }
}

/// How many cores the machine has, or fewer where the environment says so: it can ask for less
/// load and never for more, so what it says cannot raise the bound.
fn cores() -> usize {
    let real = std::thread::available_parallelism().map_or(1, usize::from);
    std::env::var("HEPH_LOAD_CORES")
        .ok()
        .and_then(|text| text.parse::<usize>().ok())
        .map_or(real, |said| said.min(real))
}

/// The one-minute load average, from the machine. A test build lets a test say it, and a shipped
/// binary reads only the machine: what the agent that runs it sets in its environment cannot make
/// the machine look idle.
fn load_average() -> Option<f64> {
    #[cfg(feature = "test-hooks")]
    if let Ok(text) = std::env::var("HEPH_LOADAVG") {
        return text.parse().ok();
    }
    crate::process::load_average()?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a number of seconds a ledger line gave, never negative and never near the limit"
)]
fn seconds_spent(ledger: &Path) -> u64 {
    notes(ledger)
        .iter()
        .map(|note| note.seconds.ceil() as u64)
        .sum()
}

fn note(ledger: &Path, record: &Note) {
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(ledger)
        && let Ok(line) = serde_json::to_string(record)
    {
        let _ = writeln!(file, "{line}");
    }
}

/// The processes that burn: all in one group of their own, niced, so that one signal ends them.
struct Burners {
    group: Option<rustix::process::Pid>,
    children: Vec<std::process::Child>,
}

fn start_burners(loops: usize, seconds: u64) -> Burners {
    let mut burners = Burners {
        group: None,
        children: Vec::new(),
    };
    let Ok(this_program) = std::env::current_exe() else {
        return burners;
    };
    for _ in 0..loops {
        let mut command = Command::new("nice");
        command
            .args(["-n", "19"])
            .arg(&this_program)
            // They end themselves a while after the load should have ended, for a helper that
            // was killed; it is the helper's own stop that ends them at the duration.
            .args(["load", "--burn", &(seconds + SELF_END_AFTER).to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        // The first starts the group and the rest join it.
        std::os::unix::process::CommandExt::process_group(
            &mut command,
            burners
                .group
                .map_or(0, |group| group.as_raw_nonzero().get()),
        );
        if let Ok(child) = command.spawn() {
            if burners.group.is_none() {
                burners.group = i32::try_from(child.id())
                    .ok()
                    .and_then(rustix::process::Pid::from_raw);
            }
            burners.children.push(child);
        }
    }
    burners
}

/// Ends the burners and reaps them, so none is left a zombie until the helper ends. Said twice, it
/// does nothing the second time.
fn stop(burners: &mut Burners) {
    if let Some(group) = burners.group.take() {
        let _ = rustix::process::kill_process_group(group, rustix::process::Signal::KILL);
    }
    for child in &mut burners.children {
        let _ = child.wait();
    }
    burners.children.clear();
}

/// One burner: spin until the time is up, or until the helper that started it is gone.
fn burn(seconds: &str) -> ExitCode {
    let deadline = Instant::now()
        + Duration::from_secs(
            seconds
                .parse::<u64>()
                .unwrap_or(0)
                .min(MOST_SECONDS + SELF_END_AFTER),
        );
    let parent = rustix::process::getppid();
    let mut counter: u64 = 0;
    while Instant::now() < deadline {
        for _ in 0..100_000 {
            counter = std::hint::black_box(counter.wrapping_mul(31).wrapping_add(7));
        }
        if rustix::process::getppid() != parent {
            break;
        }
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    const CORES: usize = 8;

    #[test]
    fn the_machines_own_load_average_is_a_number() {
        // With no test hook set in this process, it is read from the machine.
        if std::env::var_os("HEPH_LOADAVG").is_some() {
            return;
        }

        let average = load_average().expect("the machine says its load average");

        assert!(average >= 0.0 && average.is_finite(), "{average}");
    }

    #[test]
    fn half_the_cores_for_as_long_as_was_asked_when_the_machine_is_idle() {
        assert_eq!(
            plan(CORES, Some(0.5), 0, 60),
            Plan {
                loops: 4,
                seconds: 60,
                refused: None
            }
        );
    }

    #[test]
    fn a_core_count_is_halved_and_rounded_down() {
        for (cores, loops) in [(8, 4), (7, 3), (3, 1), (2, 1)] {
            assert_eq!(plan(cores, None, 0, 10).loops, loops, "{cores} cores");
        }
        assert_eq!(plan(1, None, 0, 10).loops, 0);
        assert!(plan(1, None, 0, 10).refused.is_some());
    }

    #[test]
    fn the_load_is_cut_to_what_is_left_of_five_minutes() {
        assert_eq!(plan(CORES, None, 0, 120).seconds, 120);
        assert_eq!(plan(CORES, None, 250, 120).seconds, 50);
        assert_eq!(plan(CORES, None, 299, 120).seconds, 1);
    }

    #[test]
    fn nothing_is_given_once_five_minutes_have_been() {
        for spent in [300, 301, 10_000] {
            let plan = plan(CORES, None, spent, 10);
            assert_eq!((plan.loops, plan.seconds), (0, 0), "{spent} seconds spent");
            assert!(plan.refused.expect("a reason").contains("5 minutes"));
        }
    }

    #[test]
    fn a_machine_as_loaded_as_it_has_cores_is_given_load_and_one_above_it_is_not() {
        assert_eq!(plan(CORES, Some(8.0), 0, 10).loops, 4, "equal is not above");
        assert_eq!(plan(CORES, Some(7.99), 0, 10).loops, 4);
        let busy = plan(CORES, Some(8.01), 0, 10);
        assert_eq!(busy.loops, 0);
        assert!(busy.refused.expect("a reason").contains("already loaded"));
    }

    #[test]
    fn a_ledger_is_read_back_as_it_was_noted_and_a_bad_line_is_passed_over() {
        let ledger = std::env::temp_dir().join(format!("heph-ledger-{}", std::process::id()));
        let _ = std::fs::remove_file(&ledger);
        let said = Note {
            command: "cargo test".to_owned(),
            loops: 4,
            seconds: 12.5,
            load_before: Some(1.5),
            load_after: None,
            refused: None,
        };

        note(&ledger, &said);
        std::fs::OpenOptions::new()
            .append(true)
            .open(&ledger)
            .and_then(|mut file| writeln!(file, "not json"))
            .expect("a line");
        note(&ledger, &said);

        assert_eq!(notes(&ledger), vec![said.clone(), said]);
        assert_eq!(seconds_spent(&ledger), 26);
        let _ = std::fs::remove_file(&ledger);
    }
}
