//! `heph load -- COMMAND`: a command run under artificial CPU load that has fixed bounds. The
//! bounds are what these tests hold it to: it ends by itself, it never uses more than half the
//! cores, it starts none on a machine that is already loaded, and nothing it started outlives it.

use std::path::PathBuf;
use std::process::{Command, Output};
use std::time::{Duration, Instant};

use serde_json::Value;

/// The two programs that hold the helper: the `heph` command, and the helper on its own, which a
/// worker image holds. Each limit is shown on both.
const PROGRAMS: [&str; 2] = [env!("CARGO_BIN_EXE_heph"), env!("CARGO_BIN_EXE_heph-load")];

struct Machine {
    program: &'static str,
    directory: PathBuf,
    cores: &'static str,
    load_average: &'static str,
}

impl Machine {
    fn new(
        program: &'static str,
        name: &str,
        cores: &'static str,
        load_average: &'static str,
    ) -> Self {
        let directory = std::env::temp_dir().join(format!(
            "heph-load-{name}-{}-{}",
            program.rsplit('/').next().unwrap_or("heph"),
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).expect("a directory");
        Self {
            program,
            directory,
            cores,
            load_average,
        }
    }

    fn ledger(&self) -> PathBuf {
        self.directory.join("load.jsonl")
    }

    /// Run `heph load -- sh -c SCRIPT` on this machine, with a load that lasts `seconds`.
    fn run(&self, seconds: &str, script: &str) -> Output {
        Command::new(self.program)
            .args(["load", "--", "sh", "-c", script])
            .env("HEPH_LOAD_CORES", self.cores)
            .env("HEPH_LOADAVG", self.load_average)
            .env("HEPH_LOAD_SECONDS", seconds)
            .env("HEPH_LOAD_LEDGER", self.ledger())
            .output()
            .expect("heph to run")
    }

    fn records(&self) -> Vec<Value> {
        std::fs::read_to_string(self.ledger())
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).expect("a record"))
            .collect()
    }
}

/// How many processes of this program that burn for this long (the seconds a load was asked for,
/// and the ten after it that a burner ends itself) are alive, from the process table. A load
/// asked for a length of its own is counted apart from what other tests run at the same time.
fn burners_alive(asked: u64) -> usize {
    let burning = format!("load --burn {}", asked + 10);
    let listing = Command::new("ps")
        .args(["-Ao", "command"])
        .output()
        .expect("ps to run");
    String::from_utf8_lossy(&listing.stdout)
        .lines()
        .filter(|line| line.contains(&burning))
        .count()
}

#[test]
fn the_load_ends_at_its_duration_even_when_the_command_it_wraps_goes_on() {
    for program in PROGRAMS {
        the_load_ends_at_its_duration_even_when_the_command_it_wraps_goes_on_on(program);
    }
}

fn the_load_ends_at_its_duration_even_when_the_command_it_wraps_goes_on_on(program: &'static str) {
    let machine = Machine::new(program, "duration", "8", "0.1");
    let started = Instant::now();
    // The burners end themselves ten seconds late; if none is alive a second and a half past the
    // two seconds it was asked for, it is the helper that ended them.
    let watcher = std::thread::spawn(|| {
        std::thread::sleep(Duration::from_millis(3_500));
        burners_alive(2)
    });

    let output = machine.run("2", "sleep 5; echo done");

    assert_eq!(
        watcher.join().expect("a count"),
        0,
        "the load was still there past its duration"
    );

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "done");
    let [record] = machine.records().try_into().expect("one record");
    let seconds = record["seconds"].as_f64().expect("seconds");
    assert!(
        (1.9..3.5).contains(&seconds),
        "the load lasted {seconds} seconds"
    );
    assert!(
        started.elapsed() >= Duration::from_secs(5),
        "the command was let finish"
    );
}

#[test]
fn it_never_starts_more_than_half_the_cores() {
    for program in PROGRAMS {
        it_never_starts_more_than_half_the_cores_on(program);
    }
}

fn it_never_starts_more_than_half_the_cores_on(program: &'static str) {
    // What the environment says can only lower the cores, so a machine with fewer than said has
    // the fewer.
    let real = std::thread::available_parallelism().map_or(1, usize::from);
    for (cores, said) in [("8", 8_usize), ("6", 6), ("3", 3), ("2", 2)] {
        let machine = Machine::new(program, &format!("cores-{cores}"), cores, "0.1");

        machine.run("1", "true");

        let loops = said.min(real) / 2;
        assert_eq!(
            machine.records()[0]["loops"],
            loops,
            "on {cores} cores, of {real} real"
        );
    }
}

#[test]
fn the_environment_cannot_ask_for_more_load_than_half_the_real_cores() {
    for program in PROGRAMS {
        the_environment_cannot_ask_for_more_load_than_half_the_real_cores_on(program);
    }
}

fn the_environment_cannot_ask_for_more_load_than_half_the_real_cores_on(program: &'static str) {
    let real = std::thread::available_parallelism().map_or(1, usize::from);
    let machine = Machine::new(program, "cores-raised", "4096", "0.1");

    machine.run("1", "true");

    assert!(
        machine.records()[0]["loops"].as_u64().expect("loops") <= (real / 2) as u64,
        "{:?}",
        machine.records()
    );
}

#[test]
fn a_machine_with_one_core_gets_no_load_and_the_command_still_runs() {
    for program in PROGRAMS {
        a_machine_with_one_core_gets_no_load_and_the_command_still_runs_on(program);
    }
}

fn a_machine_with_one_core_gets_no_load_and_the_command_still_runs_on(program: &'static str) {
    let machine = Machine::new(program, "one-core", "1", "0.1");

    let output = machine.run("1", "echo ran");

    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "ran");
    assert_eq!(machine.records()[0]["loops"], 0);
}

#[test]
fn it_starts_none_when_the_machine_is_already_loaded_and_says_what_it_measured() {
    for program in PROGRAMS {
        it_starts_none_when_the_machine_is_already_loaded_and_says_what_it_measured_on(program);
    }
}

fn it_starts_none_when_the_machine_is_already_loaded_and_says_what_it_measured_on(
    program: &'static str,
) {
    let machine = Machine::new(program, "loaded", "8", "9.5");

    let output = machine.run("1", "echo ran");

    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "ran",
        "the command still runs"
    );
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(
        said.contains("already loaded") && said.contains("9.5"),
        "{said}"
    );
    let record = &machine.records()[0];
    assert_eq!(record["loops"], 0);
    assert_eq!(record["load_before"], 9.5);
    assert!(
        record["refused"]
            .as_str()
            .expect("a reason")
            .contains("already loaded")
    );
}

#[test]
fn nothing_it_started_is_left_after_it_returns() {
    for program in PROGRAMS {
        nothing_it_started_is_left_after_it_returns_on(program);
    }
}

fn nothing_it_started_is_left_after_it_returns_on(program: &'static str) {
    let machine = Machine::new(program, "left", "8", "0.1");

    machine.run("30", "sleep 1");

    // The burners were told 30 seconds; they ended because the helper did.
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(burners_alive(30), 0);
}

#[test]
fn a_load_is_cut_to_what_is_left_of_five_minutes_and_refused_when_none_is() {
    for program in PROGRAMS {
        a_load_is_cut_to_what_is_left_of_five_minutes_and_refused_when_none_is_on(program);
    }
}

fn a_load_is_cut_to_what_is_left_of_five_minutes_and_refused_when_none_is_on(
    program: &'static str,
) {
    let machine = Machine::new(program, "total", "8", "0.1");
    let spent = |seconds: u64| {
        serde_json::json!({"command": "earlier", "loops": 4, "seconds": seconds, "load_before": 0.1, "load_after": 0.2, "refused": null})
            .to_string()
    };

    std::fs::write(machine.ledger(), format!("{}\n", spent(295))).expect("a ledger");
    let output = machine.run("120", "true");
    let cut = machine.records().last().expect("a record")["seconds"]
        .as_f64()
        .expect("seconds");
    assert!(cut <= 5.5, "ten seconds were not left: {cut}");
    assert!(output.status.success());

    std::fs::write(machine.ledger(), format!("{}\n", spent(300))).expect("a ledger");
    let output = machine.run("120", "echo ran");
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "ran");
    let record = machine.records().last().expect("a record").clone();
    assert_eq!(record["loops"], 0);
    assert!(
        record["refused"]
            .as_str()
            .expect("a reason")
            .contains("5 minutes"),
        "{record}"
    );
}

#[test]
fn the_wrapped_command_is_the_one_whose_answer_is_given() {
    for program in PROGRAMS {
        the_wrapped_command_is_the_one_whose_answer_is_given_on(program);
    }
}

fn the_wrapped_command_is_the_one_whose_answer_is_given_on(program: &'static str) {
    let machine = Machine::new(program, "exit", "8", "0.1");

    let output = machine.run("1", "exit 7");

    assert_eq!(output.status.code(), Some(7));
}

#[test]
fn a_duration_over_the_limit_is_cut_to_it() {
    for program in PROGRAMS {
        a_duration_over_the_limit_is_cut_to_it_on(program);
    }
}

fn a_duration_over_the_limit_is_cut_to_it_on(program: &'static str) {
    let machine = Machine::new(program, "limit", "8", "0.1");

    machine.run("100000", "true");

    // Only the command's own length is spent; what is recorded is never above the bound.
    assert!(machine.records()[0]["seconds"].as_f64().expect("seconds") <= 120.0);
}

#[test]
fn a_load_asked_for_beyond_the_limit_is_told_to_the_burners_as_the_limit() {
    for program in PROGRAMS {
        let machine = Machine::new(program, "told", "8", "0.1");
        // The burners are told the load's seconds and the ten after it that they end themselves
        // in: the limit is 120, so they are told 130 and never the 100000 that was asked for.
        let watcher = std::thread::spawn(|| {
            let mut told_the_limit = 0;
            let mut told_more = 0;
            for _ in 0..8 {
                std::thread::sleep(Duration::from_millis(300));
                told_the_limit = told_the_limit.max(burners_alive(120));
                told_more = told_more.max(burners_alive(100_000));
            }
            (told_the_limit, told_more)
        });

        machine.run("100000", "sleep 3");

        let (told_the_limit, told_more) = watcher.join().expect("counts");
        assert!(told_the_limit > 0, "no burner was told the limit");
        assert_eq!(told_more, 0, "a burner was told more than the limit");
    }
}
