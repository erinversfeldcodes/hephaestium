//! A run that shows a change under load does it through the bounded helper it is given, and what
//! the load was goes into the run's record and the pull request's description. The load itself
//! is `heph load`'s, and has its own tests; these are the executor's side: the helper is there,
//! the loads are read from where it noted them, and an agent is told how and what is refused.

mod common;

use common::{agent_script, gh_was_called, manifest, rig, run};
use contracts::v1alpha1::finished::Outcome;
use executor::adapter::Adapter;
use executor::claude_code::ClaudeCode;
use serde_json::json;
use std::path::Path;

fn load_under(command: &str) -> String {
    // The machine is stood in for, so that the test says what it measured on any machine.
    format!("HEPH_LOAD_CORES=8 HEPH_LOADAVG=0.25 HEPH_LOAD_SECONDS=1 \"$PWD.load\" {command};")
}

#[test]
fn a_run_that_shows_its_change_under_load_has_the_load_in_its_record_and_in_the_pull_request() {
    let (ran, _, _) = run(
        rig("load-run", &manifest(&[])),
        &agent_script(&load_under("sh -c 'exit 0'")),
        true,
        0,
        &common::IDENTITY,
    );

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    let record = ran.record();
    let [load] = record.loads.as_slice() else {
        panic!("one load was made: {:?}", record.loads);
    };
    // The environment says eight cores, and can say no more than the machine has.
    let real = std::thread::available_parallelism().map_or(1, usize::from);
    assert_eq!(
        load.loops,
        i32::try_from(8.min(real) / 2).unwrap_or(0),
        "half the cores"
    );
    assert!(load.command.contains("exit 0"), "{}", load.command);
    assert!((load.load_before - 0.25).abs() < 1e-9);
    assert_eq!(load.refused, "");
    let body = std::fs::read_to_string(ran.scratch.path("seen/gh-body.txt")).expect("a body");
    assert!(body.contains("## Load"), "{body}");
    assert!(body.contains(&format!("{} loops", load.loops)), "{body}");
    assert!(body.contains("exit 0"), "{body}");
}

#[test]
fn a_run_that_made_no_load_says_nothing_of_it() {
    let (ran, _, _) = run(
        rig("load-none", &manifest(&[])),
        &agent_script(""),
        true,
        0,
        &common::IDENTITY,
    );

    assert_eq!(ran.record().loads, Vec::new());
    let body = std::fs::read_to_string(ran.scratch.path("seen/gh-body.txt")).expect("a body");
    assert!(!body.contains("## Load"), "{body}");
}

#[test]
fn a_load_refused_because_the_machine_was_busy_is_in_the_record_with_why() {
    let busy = "HEPH_LOAD_CORES=8 HEPH_LOADAVG=12.5 HEPH_LOAD_SECONDS=1 \"$PWD.load\" true;";
    let (ran, _, _) = run(
        rig("load-busy", &manifest(&[])),
        &agent_script(busy),
        false,
        0,
        &common::IDENTITY,
    );

    let record = ran.record();
    assert_eq!(record.loads[0].loops, 0);
    assert!(
        record.loads[0].refused.contains("already loaded"),
        "{:?}",
        record.loads
    );
    assert!(!gh_was_called(&ran));
    assert_eq!(record.outcome, Outcome::Completed as i32);
    assert_eq!(record.refused.len(), 1, "{:?}", record.refused);
    assert_eq!(record.refused[0].layer, "load");
    assert!(record.refused[0].why.contains("already loaded"));
}

#[test]
fn the_agent_is_told_to_use_the_helper_and_that_the_other_ways_are_refused() {
    let prompt = ClaudeCode
        .plan(&common::parsed_workload(|_| {}), Path::new("/work/run-1"))
        .stdin;

    assert!(prompt.contains("/work/run-1.load"), "{prompt}");
    assert!(prompt.contains("120 seconds"), "{prompt}");
    assert!(prompt.contains("5 minutes"), "{prompt}");
    assert!(prompt.contains("half"), "{prompt}");
    assert!(
        prompt.contains("`yes`") && prompt.contains("`stress`"),
        "{prompt}"
    );
}

#[test]
fn the_loops_that_never_end_are_refused_by_the_agent_runtime() {
    let directory =
        std::env::temp_dir().join(format!("executor-load-refuse-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).expect("a directory");

    ClaudeCode
        .prepare(&common::parsed_workload(|_| {}), &directory.join("run-1"))
        .expect("to prepare");

    let settings: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(directory.join("run-1.claude-config/settings.json"))
            .expect("settings"),
    )
    .expect("JSON");
    let denied: Vec<&str> = settings["permissions"]["deny"]
        .as_array()
        .expect("a list")
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    for refused in [
        "yes",
        "stress",
        "stress-ng",
        "while true",
        "while :",
        "until false",
    ] {
        assert!(
            denied.contains(&format!("Bash({refused}:*)").as_str()),
            "{refused}: {denied:?}"
        );
    }
    assert_eq!(
        json!(denied)[0],
        "Bash(pkill:*)",
        "what was refused before still is"
    );
    let _ = std::fs::remove_dir_all(&directory);
}
