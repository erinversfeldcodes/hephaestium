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
use std::path::PathBuf;
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

use serde_json::json;

/// The longest one load lasts.
const MOST_SECONDS: u64 = 120;
/// The most load a run has, in all.
const MOST_TOTAL_SECONDS: u64 = 300;
/// How long after its duration a burner ends itself, if the helper did not end it.
const SELF_END_AFTER: u64 = 10;
/// The ledger a run's loads are noted in, when the caller gives none.
const DEFAULT_LEDGER: &str = ".heph-load.jsonl";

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

    let (loops, seconds, refused) = plan(cores, before, spent, wanted);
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
        &json!({
            "command": command.join(" "),
            "loops": loops,
            "seconds": (lasted * 100.0).round() / 100.0,
            "load_before": before,
            "load_after": load_average(),
            "refused": refused,
        }),
    );
    ExitCode::from(
        status
            .and_then(|status| status.code())
            .map_or(1, |code| u8::try_from(code).unwrap_or(1)),
    )
}

/// How many loops, for how long, and why none when none: from what the machine is and what the
/// run has had.
fn plan(
    cores: usize,
    load_average: Option<f64>,
    spent: u64,
    wanted: u64,
) -> (usize, u64, Option<String>) {
    let left = MOST_TOTAL_SECONDS.saturating_sub(spent);
    let loops = cores / 2;
    if left == 0 {
        return (
            0,
            0,
            Some("this run has had its 5 minutes of load".to_owned()),
        );
    }
    if loops == 0 {
        return (
            0,
            0,
            Some(format!("{cores} core is too few to load by half")),
        );
    }
    if let Some(average) = load_average
        && average > f64::from(u32::try_from(cores).unwrap_or(u32::MAX))
    {
        return (
            0,
            0,
            Some(format!(
                "the machine is already loaded (load average {average}, on {cores} cores), so none is added and that figure is what was measured"
            )),
        );
    }
    (loops, wanted.min(left), None)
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
    let output = Command::new("uptime").output().ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let after = text.split("load average").nth(1)?;
    after
        .trim_start_matches(['s', ':', ' '])
        .split([' ', ','])
        .find(|word| !word.is_empty())?
        .replace(',', ".")
        .parse()
        .ok()
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a number of seconds a ledger line gave, never negative and never near the limit"
)]
fn seconds_spent(ledger: &PathBuf) -> u64 {
    std::fs::read_to_string(ledger)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter_map(|record| record["seconds"].as_f64())
        .map(|seconds| seconds.ceil() as u64)
        .sum()
}

fn note(ledger: &PathBuf, record: &serde_json::Value) {
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(ledger) {
        let _ = writeln!(file, "{record}");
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
