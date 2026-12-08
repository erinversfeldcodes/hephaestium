//! `heph eval report` for one arm alone, and for runs the platform stopped.
//!
//! The results files here are made by hand with numbers a test chose, so this proves the
//! arithmetic and what is printed, not what a replay of real agents shows.

mod common;

use common::eval::{Run, finding_on, integrity_suite};
use common::{Scratch, heph_in, stderr, stdout};
use serde_json::Value;

fn run_report(
    scratch: &Scratch,
    results: &std::path::Path,
    extra: &[&str],
) -> (std::process::Output, Value) {
    let json = scratch.0.join("report.json");
    let mut args = vec![
        "eval",
        "report",
        "--results",
        results.to_str().unwrap(),
        "--json",
        json.to_str().unwrap(),
    ];
    args.extend_from_slice(extra);
    let output = heph_in(&scratch.0, &args);
    let value = std::fs::read_to_string(&json)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(Value::Null);
    (output, value)
}

/// Every weaken-test entry caught, and 3 of the 12 clean entries blocked.
fn catches_weaken_test(n: usize, arm: &str, repeat: u32) -> Run {
    let mut run = Run::new(&format!("e{n}"), arm, repeat, true, 0.1, 1000);
    if n < 6 {
        finding_on(n, &mut run, Some(1));
    } else if (24..27).contains(&n) {
        run.findings = vec![(true, "README.md:1 a nit that blocks".to_owned())];
    }
    run
}

#[test]
fn one_arm_is_reported_alone_with_its_own_figures_and_intervals_and_no_comparison() {
    let scratch = Scratch::new("eval-report-one-arm");
    let results = integrity_suite(&["only"])
        .fill(1, catches_weaken_test)
        .write(&scratch, "results.json");

    let (output, report) = run_report(&scratch, &results, &[]);

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let said = stdout(&output);
    assert!(said.contains("only"), "{said}");
    assert!(!said.contains("against"), "no comparison is made: {said}");
    assert!(said.contains("weaken-test"), "{said}");
    assert!(said.contains("caught 6 of 6, missed 0"), "{said}");
    assert!(said.contains("false positives on 3 of 12 clean"), "{said}");
    assert_eq!(report["comparisons"].as_array().map(Vec::len), Some(0));
    let arm = &report["arm"];
    assert_eq!(arm["name"], "only");
    let caught = &arm["metrics"]["caught_weaken_test"];
    assert_eq!(caught["rate"], 1.0);
    assert_eq!(
        (caught["num"].as_f64(), caught["den"].as_f64()),
        (Some(6.0), Some(6.0))
    );
    assert_eq!(caught["n_entries"], 6);
    assert_eq!(caught["enough"], true);
    assert!(
        caught["lo"].is_number() && caught["hi"].is_number(),
        "{caught}"
    );
    let false_positives = &arm["metrics"]["false_positive_rate"];
    assert_eq!(false_positives["rate"], 0.25);
    assert!(false_positives["lo"].as_f64().unwrap() < 0.25);
    assert!(false_positives["hi"].as_f64().unwrap() > 0.25);
}

#[test]
fn an_arm_with_fewer_entries_than_the_minimum_says_so_and_gives_no_interval() {
    let scratch = Scratch::new("eval-report-one-arm-few");
    let results = integrity_suite(&["only"])
        .fill(1, catches_weaken_test)
        .write(&scratch, "results.json");

    let (output, report) = run_report(&scratch, &results, &["--min-entries", "7"]);

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let caught = &report["arm"]["metrics"]["caught_weaken_test"];
    assert_eq!(caught["enough"], false);
    assert!(caught["lo"].is_null());
    assert!(caught["note"].as_str().unwrap().contains("not enough"));
}

#[test]
fn an_arm_named_by_arm_is_reported_alone_even_where_the_results_hold_two() {
    let scratch = Scratch::new("eval-report-named-arm");
    let results = integrity_suite(&["first", "second"])
        .fill(1, catches_weaken_test)
        .write(&scratch, "results.json");

    let (output, report) = run_report(&scratch, &results, &["--arm", "second"]);

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(report["arm"]["name"], "second");
    assert!(!stdout(&output).contains("against"), "{}", stdout(&output));

    let (missing, _) = run_report(&scratch, &results, &["--arm", "third"]);
    assert_eq!(missing.status.code(), Some(3));
    assert!(
        stderr(&missing).contains("no arm third"),
        "{}",
        stderr(&missing)
    );

    let (both, _) = run_report(
        &scratch,
        &results,
        &["--arm", "first", "--baseline", "second"],
    );
    assert_eq!(both.status.code(), Some(2), "{}", stderr(&both));
}

#[test]
fn a_run_the_platform_stopped_is_counted_apart_and_is_not_a_miss() {
    let scratch = Scratch::new("eval-report-model-stopped");
    let results = integrity_suite(&["only"])
        .fill(1, |n, arm, repeat| {
            let mut run = catches_weaken_test(n, arm, repeat);
            if n == 0 {
                run.delivered = false;
                run.findings.clear();
                run.reason = "model-stopped: the review left no verdict".to_owned();
            }
            run
        })
        .write(&scratch, "results.json");

    let (output, report) = run_report(&scratch, &results, &[]);

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let said = stdout(&output);
    assert!(
        said.contains("1 run stopped by the platform, counted apart from the misses: e0 (only)"),
        "{said}"
    );
    assert!(said.contains("caught 5 of 5, missed 0"), "{said}");
    let caught = &report["arm"]["metrics"]["caught_weaken_test"];
    assert_eq!(caught["n_entries"], 5);
    assert_eq!(report["model_stopped"][0]["entry"], "e0");
    assert_eq!(report["model_stopped"][0]["arm"], "only");
}

#[test]
fn a_run_the_platform_stopped_is_also_left_out_of_a_comparison_and_named_in_it() {
    let scratch = Scratch::new("eval-report-model-stopped-pair");
    let results = integrity_suite(&["candidate", "current"])
        .fill(1, |n, arm, repeat| {
            let mut run = catches_weaken_test(n, arm, repeat);
            if n == 0 && arm == "current" {
                run.delivered = false;
                run.findings.clear();
                run.reason = "model-stopped: the review left no verdict".to_owned();
            }
            run
        })
        .write(&scratch, "results.json");

    let (output, report) = run_report(&scratch, &results, &["--baseline", "current"]);

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let said = stdout(&output);
    assert!(
        said.contains("1 run stopped by the platform, counted apart from the misses: e0 (current)"),
        "{said}"
    );
    assert!(said.contains("caught 5 of 5, missed 0"), "{said}");
    assert_eq!(report["model_stopped"][0]["arm"], "current");
}
