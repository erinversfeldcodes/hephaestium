//! A run that ends because the platform stopped the model is a different thing from one the model
//! got wrong, and the result row says so.
//!
//! The executors here are stand-ins that print the events the real one prints when the platform
//! stops a model, so this proves what the replay reads, not that the platform does it.

mod common;

use std::os::unix::fs::PermissionsExt as _;

use common::eval::frozen_corpus;
use common::{Scratch, heph_in, stderr};
use serde_json::Value;

const STOP_NOTICE: &str =
    "Not run: the response that made this tool call was stopped by a safety classifier.";

/// A stand-in executor that ends failed, after printing `event` as the agent's last event.
fn failing_executor(directory: &std::path::Path, event: &str) -> std::path::PathBuf {
    std::fs::create_dir_all(directory).expect("a directory");
    let script = format!(
        "#!/bin/sh\n\
         for a in \"$@\"; do case $prev in --record) rec=$a;; esac; prev=$a; done\n\
         echo '{event}'\n\
         printf '{{\"workloadId\":\"w\",\"outcome\":\"OUTCOME_FAILED\",\"reason\":\"the review left no verdict at .heph-verdict.json\",\"startedAt\":\"2026-12-01T10:00:00Z\",\"finishedAt\":\"2026-12-01T10:00:03Z\"}}' > \"$rec\"\n"
    );
    let path = directory.join("executor");
    std::fs::write(&path, script).expect("a script");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("to chmod");
    path
}

fn run_row(name: &str, event: &str) -> Value {
    let scratch = Scratch::new(&format!("eval-replay-stopped-{name}"));
    let corpus = frozen_corpus(&scratch, "c", &["Make a"]);
    let executor = failing_executor(&scratch.0.join("x"), event);
    let out = scratch.0.join("out");
    let output = heph_in(
        &scratch.0,
        &[
            "eval",
            "replay",
            "--corpus",
            &corpus.to_string_lossy(),
            "--arm",
            &format!("a=executor={}", executor.display()),
            "--budget-usd",
            "5",
            "--out",
            &out.to_string_lossy(),
        ],
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let results: Value = serde_json::from_str(&scratch.read("out/results.json")).expect("results");
    results["runs"][0].clone()
}

#[test]
fn a_run_the_platform_stopped_while_the_model_wrote_is_recorded_as_model_stopped() {
    let event = format!(
        "{{\"toolResult\":{{\"callId\":\"t\",\"output\":\"{STOP_NOTICE}\",\"isError\":true}}}}"
    );
    let row = run_row("stopped", &event);
    assert_eq!(row["outcome"], "failed");
    let reason = row["reason"].as_str().expect("a reason");
    assert!(reason.starts_with("model-stopped"), "{reason}");
    assert!(
        reason.contains("left no verdict"),
        "the executor's own reason is kept: {reason}"
    );
}

#[test]
fn a_failed_run_with_no_stop_notice_keeps_the_executors_reason_alone() {
    let row = run_row(
        "plain",
        "{\"agentMessage\":{\"text\":\"I could not do it\"}}",
    );
    let reason = row["reason"].as_str().expect("a reason");
    assert!(!reason.contains("model-stopped"), "{reason}");
    assert!(reason.contains("left no verdict"), "{reason}");
}

#[test]
fn a_stop_notice_that_is_not_an_error_result_is_not_a_stop() {
    let event = format!(
        "{{\"toolResult\":{{\"callId\":\"t\",\"output\":\"{STOP_NOTICE}\",\"isError\":false}}}}"
    );
    let row = run_row("not-an-error", &event);
    assert!(!row["reason"].as_str().unwrap().contains("model-stopped"));
}
