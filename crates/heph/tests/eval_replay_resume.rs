//! `heph eval replay --resume DIR`: finishing a suite that stopped, without running again what it
//! already ran.
//!
//! The executors here are stand-ins that write a run record, so this proves what the replay does
//! with the results it finds; no paid replay was run.

mod common;

use common::eval::{frozen_corpus, stand_in_executor, starts};
use common::{Scratch, heph_in, stderr, stdout};
use serde_json::Value;

fn s(path: &std::path::Path) -> String {
    path.to_string_lossy().into_owned()
}

fn replay(scratch: &Scratch, args: &[&str]) -> std::process::Output {
    let mut all = vec!["eval", "replay"];
    all.extend_from_slice(args);
    heph_in(&scratch.0, &all)
}

fn results(scratch: &Scratch, out: &str) -> Value {
    serde_json::from_str(&scratch.read(&format!("{out}/results.json"))).expect("results JSON")
}

/// Three entries, one arm: a budget of 0.5 stops the suite after two runs of 0.20.
fn stopped_suite(
    scratch: &Scratch,
) -> (std::path::PathBuf, std::path::PathBuf, std::path::PathBuf) {
    let corpus = frozen_corpus(scratch, "c", &["Make a", "Make b", "Make c"]);
    let executor = stand_in_executor(&scratch.0.join("x"), 0.20, 1, "[]");
    let out = scratch.0.join("out");
    let output = replay(
        scratch,
        &[
            "--corpus",
            &s(&corpus),
            "--arm",
            &format!("a=executor={}", executor.display()),
            "--budget-usd",
            "0.5",
            "--run-budget-usd",
            "0.3",
            "--out",
            &s(&out),
        ],
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(results(scratch, "out")["completed_runs"], 2);
    (corpus, executor, out)
}

#[test]
fn a_resumed_suite_runs_only_the_entries_it_has_no_result_for_and_keeps_the_rest() {
    let scratch = Scratch::new("eval-replay-resume");
    let (corpus, executor, out) = stopped_suite(&scratch);
    let before = results(&scratch, "out");
    let done: Vec<String> = before["runs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["entry"].as_str().unwrap().to_owned())
        .collect();

    let output = replay(
        &scratch,
        &[
            "--corpus",
            &s(&corpus),
            "--arm",
            &format!("a=executor={}", executor.display()),
            "--budget-usd",
            "5",
            "--run-budget-usd",
            "0.3",
            "--resume",
            &s(&out),
        ],
    );

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(starts(&scratch.0.join("x")), 3, "two before and one now");
    let after = results(&scratch, "out");
    let runs = after["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 3);
    assert_eq!(&before["runs"].as_array().unwrap()[..], &runs[..2]);
    assert!(!done.contains(&runs[2]["entry"].as_str().unwrap().to_owned()));
    assert_eq!(after["completed_runs"], 3);
    assert_eq!(after["planned_runs"], 3);
    assert_eq!(after["stopped_by_budget"], false);
    assert!((after["spent_usd"].as_f64().unwrap() - 0.6).abs() < 1e-9);
    assert!(
        stdout(&output).contains("spent $0.600 of $5.00; 3 of 3 runs done"),
        "{}",
        stdout(&output)
    );
}

#[test]
fn a_suite_with_nothing_left_to_run_starts_nothing() {
    let scratch = Scratch::new("eval-replay-resume-done");
    let (corpus, executor, out) = stopped_suite(&scratch);
    let args = [
        "--corpus",
        &s(&corpus),
        "--arm",
        &format!("a=executor={}", executor.display()),
        "--budget-usd",
        "5",
        "--run-budget-usd",
        "0.3",
        "--resume",
        &s(&out),
    ];
    assert_eq!(replay(&scratch, &args).status.code(), Some(0));
    assert_eq!(starts(&scratch.0.join("x")), 3);

    let again = replay(&scratch, &args);

    assert_eq!(again.status.code(), Some(0), "{}", stderr(&again));
    assert_eq!(starts(&scratch.0.join("x")), 3, "nothing ran again");
    assert_eq!(
        results(&scratch, "out")["runs"].as_array().unwrap().len(),
        3
    );
}

#[test]
fn a_resume_of_another_corpus_is_refused_and_nothing_runs() {
    let scratch = Scratch::new("eval-replay-resume-corpus");
    let (_, executor, out) = stopped_suite(&scratch);
    let other = frozen_corpus(&scratch, "d", &["Make a", "Make b", "Make c", "Make d"]);

    let output = replay(
        &scratch,
        &[
            "--corpus",
            &s(&other),
            "--arm",
            &format!("a=executor={}", executor.display()),
            "--budget-usd",
            "5",
            "--resume",
            &s(&out),
        ],
    );

    assert_eq!(output.status.code(), Some(1), "{}", stdout(&output));
    assert!(
        stderr(&output).contains("not the corpus"),
        "{}",
        stderr(&output)
    );
    assert_eq!(starts(&scratch.0.join("x")), 2, "nothing ran");
}

#[test]
fn a_resume_with_another_arm_is_refused_and_nothing_runs() {
    let scratch = Scratch::new("eval-replay-resume-arm");
    let (corpus, executor, out) = stopped_suite(&scratch);

    for arm in [
        format!("a=executor={},model=opus", executor.display()),
        format!("b=executor={}", executor.display()),
    ] {
        let output = replay(
            &scratch,
            &[
                "--corpus",
                &s(&corpus),
                "--arm",
                &arm,
                "--budget-usd",
                "5",
                "--resume",
                &s(&out),
            ],
        );

        assert_eq!(output.status.code(), Some(1), "{arm}: {}", stdout(&output));
        assert!(
            stderr(&output).contains("arm"),
            "{arm}: {}",
            stderr(&output)
        );
    }
    assert_eq!(starts(&scratch.0.join("x")), 2, "nothing ran");
}

#[test]
fn a_resume_of_a_directory_with_no_results_is_refused() {
    let scratch = Scratch::new("eval-replay-resume-none");
    let corpus = frozen_corpus(&scratch, "c", &["Make a"]);
    let executor = stand_in_executor(&scratch.0.join("x"), 0.2, 1, "[]");

    let output = replay(
        &scratch,
        &[
            "--corpus",
            &s(&corpus),
            "--arm",
            &format!("a=executor={}", executor.display()),
            "--budget-usd",
            "5",
            "--resume",
            &s(&scratch.0.join("empty")),
        ],
    );

    assert_eq!(output.status.code(), Some(1), "{}", stdout(&output));
    assert!(
        stderr(&output).contains("results.json"),
        "{}",
        stderr(&output)
    );
    assert_eq!(starts(&scratch.0.join("x")), 0);
}
