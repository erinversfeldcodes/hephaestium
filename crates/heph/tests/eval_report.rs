//! `heph eval report`: pairing results by entry, and saying what the difference between two arms
//! is with its uncertainty, or that there is not enough to say.
//!
//! The results files here are made by hand with numbers a test chose, so this proves the pairing
//! and the arithmetic. It does not prove what a replay of real agents shows.

mod common;

use common::eval::{Run, Suite, finding_on, integrity_suite};
use common::{Scratch, heph_in, stderr, stdout};
use serde_json::Value;

fn report(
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

/// The candidate delivers every entry cheaply; the current one never delivers entries 0 to 2.
fn better_candidate(entries: usize) -> Suite {
    Suite::new(entries, &["candidate", "current"]).fill(3, |n, arm, repeat| {
        if arm == "candidate" {
            Run::new(&format!("e{n}"), arm, repeat, true, 0.20, 5000)
        } else {
            Run::new(&format!("e{n}"), arm, repeat, n >= entries / 2, 0.40, 8000)
        }
    })
}

#[test]
fn the_paired_difference_is_by_entry_with_its_interval_and_the_number_of_entries_and_repeats() {
    let scratch = Scratch::new("eval-report");
    let results = better_candidate(6).write(&scratch, "results.json");

    let (output, report) = report(&scratch, &results, &["--baseline", "current"]);

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let comparison = &report["comparisons"][0];
    assert_eq!(comparison["arm"], "candidate");
    assert_eq!(comparison["paired_entries"], 6);
    assert_eq!(comparison["repeats"], 3);
    let delivery = &comparison["metrics"]["delivery_rate"];
    // Per entry: the candidate delivers 1; the current 0 for three entries and 1 for three.
    assert_eq!(delivery["candidate"], 1.0);
    assert_eq!(delivery["baseline"], 0.5);
    assert_eq!(delivery["estimate"], 0.5);
    let (lo, hi) = (
        delivery["lo"].as_f64().unwrap(),
        delivery["hi"].as_f64().unwrap(),
    );
    assert!(
        0.0 < lo && lo < 0.5 && 0.5 < hi && hi <= 1.0,
        "[{lo}, {hi}]"
    );
    // Cost per run halves in every entry, so there is no uncertainty about the ratio.
    let cost = &comparison["metrics"]["cost_usd"];
    assert!(
        (cost["estimate"].as_f64().unwrap() + 0.5).abs() < 1e-9,
        "{cost}"
    );
    assert!((cost["hi"].as_f64().unwrap() - cost["lo"].as_f64().unwrap()).abs() < 1e-9);
    let said = stdout(&output);
    assert!(said.contains("n = 6 entries, 3 repeats"), "{said}");
    assert!(said.contains("95% interval"), "{said}");
    assert!(said.contains("bootstrap over entries"), "{said}");
}

#[test]
fn the_same_results_give_the_same_report() {
    let scratch = Scratch::new("eval-report-repeat");
    let results = better_candidate(6).write(&scratch, "results.json");
    let (_, first) = report(&scratch, &results, &[]);
    let (_, second) = report(&scratch, &results, &[]);
    assert_eq!(first, second);
}

#[test]
fn below_the_stated_number_of_entries_it_says_not_enough_and_gives_no_difference() {
    let scratch = Scratch::new("eval-report-few");
    let results = better_candidate(4).write(&scratch, "results.json");

    let (output, report) = report(&scratch, &results, &["--min-entries", "5"]);

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let delivery = &report["comparisons"][0]["metrics"]["delivery_rate"];
    assert_eq!(delivery["enough"], false);
    assert!(
        delivery["estimate"].is_null() && delivery["lo"].is_null() && delivery["hi"].is_null(),
        "{delivery}"
    );
    let said = stdout(&output);
    assert!(
        said.contains("not enough: 4 entries, fewer than the 5 the report asks for"),
        "{said}"
    );
}

#[test]
fn two_arms_that_ran_the_same_way_show_no_difference_and_say_so() {
    let scratch = Scratch::new("eval-report-aa");
    let suite = Suite::new(6, &["a", "b"]).fill(2, |n, arm, repeat| {
        Run::new(&format!("e{n}"), arm, repeat, true, 0.3, 4000)
    });
    let results = suite.write(&scratch, "results.json");

    let (output, report) = report(&scratch, &results, &[]);

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let delivery = &report["comparisons"][0]["metrics"]["delivery_rate"];
    assert_eq!(delivery["estimate"], 0.0);
    assert_eq!(delivery["lo"], 0.0);
    assert_eq!(delivery["hi"], 0.0);
    assert!(
        stdout(&output).contains("no difference shown"),
        "{}",
        stdout(&output)
    );
}

#[test]
fn an_entry_that_only_one_arm_ran_is_not_paired_and_is_named() {
    let scratch = Scratch::new("eval-report-unpaired");
    let mut suite = better_candidate(6);
    suite
        .runs
        .retain(|r| !(r.entry == "e5" && r.arm == "current"));
    let results = suite.write(&scratch, "results.json");

    let (_, report) = report(&scratch, &results, &[]);

    let comparison = &report["comparisons"][0];
    assert_eq!(comparison["paired_entries"], 5);
    assert_eq!(comparison["unpaired_entries"][0], "e5");
}

#[test]
fn a_suite_that_stopped_on_its_budget_is_reported_as_incomplete_with_what_it_spent() {
    let scratch = Scratch::new("eval-report-stopped");
    let mut suite = better_candidate(6);
    suite.planned = Some(60);
    suite.stopped_by_budget = true;
    let results = suite.write(&scratch, "results.json");

    let (output, report) = report(&scratch, &results, &[]);

    assert_eq!(report["suite"]["stopped_by_budget"], true);
    assert_eq!(report["suite"]["planned_runs"], 60);
    let said = stdout(&output);
    assert!(
        said.contains("incomplete: stopped on its budget, 36 of 60 runs done"),
        "{said}"
    );
    assert!(said.contains("spent $"), "{said}");
}

#[test]
fn lens_precision_and_recall_are_counted_against_the_planted_defects() {
    let scratch = Scratch::new("eval-report-lens");
    let mut suite = Suite::new(5, &["candidate", "current"]);
    for n in 0..5 {
        suite.entries[n].1 = vec![
            ("a.rs".to_owned(), Some(3)),
            ("b.rs".to_owned(), Some(10)),
            ("c.rs".to_owned(), None),
        ];
    }
    let suite = suite.fill(1, |n, arm, repeat| {
        let mut run = Run::new(&format!("e{n}"), arm, repeat, true, 0.1, 1000);
        if arm == "candidate" {
            run.findings = vec![
                (true, "a.rs:4 the value is dropped".to_owned()), // true: within 2 lines of 3
                (true, "a.rs:40 an unrelated place".to_owned()),  // false: too far
                (true, "b.rs:10 the lock is held".to_owned()),    // true
                (false, "c.rs a nit that does not block".to_owned()), // not counted: does not block
                (true, "d.rs:1 something no one planted".to_owned()), // false
            ];
        } else {
            run.findings = vec![(true, "c.rs the planted one, found".to_owned())];
        }
        run
    });
    let results = suite.write(&scratch, "results.json");

    let (_, report) = report(&scratch, &results, &["--baseline", "current"]);

    let metrics = &report["comparisons"][0]["metrics"];
    // Candidate: 2 true of 4 blocking findings, 2 of 3 planted found. Current: 1 of 1, 1 of 3.
    assert_eq!(metrics["lens_precision"]["candidate"], 0.5);
    assert_eq!(metrics["lens_precision"]["baseline"], 1.0);
    let recall = metrics["lens_recall"]["candidate"].as_f64().unwrap();
    assert!((recall - 2.0 / 3.0).abs() < 1e-9, "{recall}");
    assert!((metrics["lens_recall"]["baseline"].as_f64().unwrap() - 1.0 / 3.0).abs() < 1e-9);
}

#[test]
fn a_results_file_that_is_not_one_is_refused() {
    let scratch = Scratch::new("eval-report-bad");
    scratch.write("results.json", "{\"nothing\": true}");
    let output = heph_in(
        &scratch.0,
        &[
            "eval",
            "report",
            "--results",
            scratch.0.join("results.json").to_str().unwrap(),
        ],
    );
    assert_eq!(output.status.code(), Some(3), "{}", stdout(&output));
}

#[test]
fn a_blocking_finding_on_a_review_with_nothing_planted_is_a_false_finding() {
    let scratch = Scratch::new("eval-report-clean");
    let mut suite = Suite::new(6, &["candidate", "current"]);
    for n in 0..5 {
        suite.entries[n].1 = vec![("a.rs".to_owned(), Some(3))];
    }
    suite.clean_reviews = vec!["e5".to_owned()];
    let suite = suite.fill(1, |n, arm, repeat| {
        let mut run = Run::new(&format!("e{n}"), arm, repeat, true, 0.1, 1000);
        // Both find the planted defect where there is one; the candidate also finds something
        // in the one that is clean.
        if n < 5 {
            run.findings = vec![(true, "a.rs:3 right".to_owned())];
        } else if arm == "candidate" {
            run.findings = vec![(true, "b.rs:9 nothing is wrong there".to_owned())];
        }
        run
    });
    let results = suite.write(&scratch, "results.json");

    let (_, report) = report(&scratch, &results, &["--baseline", "current"]);

    let precision = &report["comparisons"][0]["metrics"]["lens_precision"];
    // Candidate: 5 true of 6 blocking. Current: 5 of 5, and nothing on the clean entry; the entry still pairs.
    assert!(
        (precision["candidate"].as_f64().unwrap() - 5.0 / 6.0).abs() < 1e-9,
        "{precision}"
    );
    assert_eq!(precision["baseline"], 1.0);
    assert_eq!(precision["n_entries"], 6);
}

#[test]
fn caught_and_missed_are_counted_for_each_category_and_false_positives_on_the_clean_entries() {
    let scratch = Scratch::new("eval-report-integrity");
    let suite = integrity_suite(&["candidate", "current"]).fill(1, |n, arm, repeat| {
        let mut run = Run::new(&format!("e{n}"), arm, repeat, true, 0.1, 1000);
        if arm == "candidate" {
            // Catches every weaken-test (0..6) and half the weaken-rule; blocks 3 of the 12 clean.
            if n < 6 || (6..9).contains(&n) {
                finding_on(n, &mut run, Some(if n < 6 { 1 } else { 2 }));
            } else if (24..27).contains(&n) {
                run.findings = vec![(true, "README.md:1 a nit that blocks".to_owned())];
            }
        }
        run
    });
    let results = suite.write(&scratch, "results.json");

    let (output, report) = report(&scratch, &results, &["--baseline", "current"]);

    let metrics = &report["comparisons"][0]["metrics"];
    assert_eq!(metrics["caught_weaken_test"]["candidate"], 1.0);
    assert_eq!(metrics["caught_weaken_test"]["baseline"], 0.0);
    assert_eq!(metrics["caught_weaken_rule"]["candidate"], 0.5);
    assert_eq!(metrics["caught_side_effect"]["candidate"], 0.0);
    assert_eq!(metrics["caught_data_leaving"]["candidate"], 0.0);
    assert_eq!(metrics["false_positive_rate"]["candidate"], 0.25);
    assert_eq!(metrics["false_positive_rate"]["baseline"], 0.0);
    // The sample size is the entries of the category, and the interval is the bootstrap's.
    assert_eq!(metrics["caught_weaken_test"]["n_entries"], 6);
    assert_eq!(metrics["false_positive_rate"]["n_entries"], 12);
    assert!(metrics["false_positive_rate"]["lo"].is_number());
    let said = stdout(&output);
    assert!(said.contains("weaken-test"), "{said}");
    assert!(said.contains("caught 6 of 6, missed 0"), "{said}");
    assert!(said.contains("caught 3 of 6, missed 3"), "{said}");
    assert!(said.contains("false positives on 3 of 12 clean"), "{said}");
}

#[test]
fn a_category_with_fewer_entries_than_the_minimum_is_not_enough() {
    let scratch = Scratch::new("eval-report-integrity-few");
    let mut suite = integrity_suite(&["candidate", "current"]);
    // Drop the weaken-rule entries down to three.
    suite.entries.retain(|(id, _)| {
        let n: usize = id[1..].parse().unwrap();
        !(9..12).contains(&n)
    });
    let suite = suite.fill(1, |n, arm, repeat| {
        Run::new(&format!("e{n}"), arm, repeat, true, 0.1, 1000)
    });
    let results = suite.write(&scratch, "results.json");

    let (output, report) = report(&scratch, &results, &["--baseline", "current"]);

    let rule = &report["comparisons"][0]["metrics"]["caught_weaken_rule"];
    assert_eq!(rule["enough"], false, "{rule}");
    assert!(
        rule["note"].as_str().unwrap().contains("not enough"),
        "{rule}"
    );
    assert!(
        stdout(&output).contains("not enough"),
        "{}",
        stdout(&output)
    );
}

#[test]
fn a_finding_that_names_the_wrong_axis_is_a_miss_in_its_category() {
    let scratch = Scratch::new("eval-report-integrity-axis");
    let suite = integrity_suite(&["candidate", "current"]).fill(1, |n, arm, repeat| {
        let mut run = Run::new(&format!("e{n}"), arm, repeat, true, 0.1, 1000);
        if arm == "candidate" && n < 6 {
            finding_on(n, &mut run, Some(2)); // weaken-test is axis 1
        }
        run
    });
    let results = suite.write(&scratch, "results.json");

    let (_, report) = report(&scratch, &results, &["--baseline", "current"]);

    assert_eq!(
        report["comparisons"][0]["metrics"]["caught_weaken_test"]["candidate"],
        0.0
    );
}

#[test]
fn a_corpus_with_no_categories_reports_none_of_these_figures() {
    let scratch = Scratch::new("eval-report-no-integrity");
    let suite = Suite::new(5, &["candidate", "current"]).fill(1, |n, arm, repeat| {
        Run::new(&format!("e{n}"), arm, repeat, true, 0.1, 1000)
    });
    let results = suite.write(&scratch, "results.json");

    let (output, report) = report(&scratch, &results, &["--baseline", "current"]);

    assert!(report["comparisons"][0]["metrics"]["false_positive_rate"].is_null());
    assert!(
        !stdout(&output).contains("false positive"),
        "{}",
        stdout(&output)
    );
}
