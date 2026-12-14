//! The load helper on its own (`heph-load`), which a worker image holds under the name `heph` so
//! that a skill's `heph load -- COMMAND` is true there. A contained run must not gain anything
//! else of the `heph` command: it could start a worker, run a ticket or reach the control plane
//! and the code host. These tests hold it to `load` and to nothing else. The limits of the load
//! itself are shown on this program as on `heph` in `load.rs`.

use std::path::PathBuf;
use std::process::{Command, Output};

const HELPER: &str = env!("CARGO_BIN_EXE_heph-load");

fn scratch(name: &str) -> PathBuf {
    let directory =
        std::env::temp_dir().join(format!("heph-load-front-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).expect("a directory");
    directory
}

/// Run the helper with these arguments in an empty directory, on an idle machine, so that
/// anything it did leaves a file there.
fn run(name: &str, arguments: &[&str]) -> (Output, PathBuf) {
    let directory = scratch(name);
    let output = Command::new(HELPER)
        .args(arguments)
        .current_dir(&directory)
        .env("HEPH_LOADAVG", "0.1")
        .env("HEPH_LOAD_LEDGER", directory.join("ledger.jsonl"))
        .output()
        .expect("the helper to run");
    (output, directory)
}

fn assert_refused(arguments: &[&str], output: &Output, directory: &std::path::Path) {
    assert_eq!(
        output.status.code(),
        Some(2),
        "{arguments:?} was not refused: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stdout.is_empty(), "{arguments:?} printed something");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("load"),
        "{arguments:?} was refused without saying what the helper does"
    );
    assert_eq!(
        std::fs::read_dir(directory).expect("a directory").count(),
        0,
        "{arguments:?} left something behind"
    );
}

#[test]
fn it_refuses_every_subcommand_of_the_heph_command_but_load() {
    let others = [
        &["worker", "--control-plane", "http://127.0.0.1:9"][..],
        &["run", "1"],
        &["attach", "x"],
        &["workload", "1"],
        &["sync"],
        &["eval", "gate"],
        &["gate", "run"],
        &["baseline", "check"],
        &["lenses"],
        &["refine", "1"],
        &["watch"],
        &["redteam"],
        &["caches"],
        &["help"],
        &["-h"],
        &["--help"],
        &["version"],
        &["Load", "--", "true"],
        &["load-"],
        &[],
    ];
    for arguments in others {
        let (output, directory) = run("others", arguments);

        assert_refused(arguments, &output, &directory);
    }
}

#[test]
fn it_refuses_every_flag_it_does_not_know() {
    let unknown = [
        &["load"][..],
        &["load", "--"],
        &["load", "--seconds", "5", "--", "true"],
        &["load", "--cores", "64", "--", "true"],
        &["load", "--ledger", "x", "--", "true"],
        &["load", "-x", "true"],
        &["load", "true"],
        &["load", "--burn"],
        &["load", "--burn", "5", "extra"],
        &["load", "--burn=5"],
        &["--version", "extra"],
        &["--", "true"],
        &["--burn", "5"],
    ];
    for arguments in unknown {
        let (output, directory) = run("unknown", arguments);

        assert_refused(arguments, &output, &directory);
    }
}

#[test]
fn the_one_flag_it_has_besides_load_is_its_version() {
    for flag in ["--version", "-V"] {
        let (output, _) = run("version", &[flag]);

        assert!(output.status.success(), "{flag}");
        assert!(
            String::from_utf8_lossy(&output.stdout).starts_with("heph-load "),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
    }
}

#[test]
fn load_runs_the_command_after_it_and_gives_its_answer() {
    let (output, directory) = run("runs", &["load", "--", "sh", "-c", "echo ran; exit 3"]);

    assert_eq!(output.status.code(), Some(3));
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "ran");
    assert!(
        directory.join("ledger.jsonl").exists(),
        "the load was not noted"
    );
}

#[test]
fn the_helper_holds_none_of_the_other_commands_text() {
    // The helper is built from the same crate as `heph`, and a command it does not dispatch is
    // not linked in: the text of the other commands is not in the file.
    let bytes = std::fs::read(HELPER).expect("the helper");
    let holds = |needle: &str| {
        bytes
            .windows(needle.len())
            .any(|window| window == needle.as_bytes())
    };
    for text in ["--control-plane", "--workloads", "gh repo clone"] {
        assert!(!holds(text), "the helper holds {text:?}");
    }
}
