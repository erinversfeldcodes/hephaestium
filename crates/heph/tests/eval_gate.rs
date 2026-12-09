//! `heph eval gate`: the decision whether a candidate may be released, from a paired comparison
//! with a candidate and the current release, against thresholds a person wrote.
//!
//! The results here are made by hand with numbers a test chose. Each test that expects a failure
//! is a planted violation: it shows the gate refuses what it is meant to refuse. What the
//! numbers of a real replay would show is not proven here.

mod common;

use common::eval::{Run, Suite, finding_on, integrity_suite};
use common::{Scratch, heph_in, stderr, stdout};
use serde_json::Value;

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

const THRESHOLDS: &str = "min_entries = 5\nrequire_complete = true\nmax_suite_spend_usd = 50.0\n\n[delivery_rate]\nmax_drop = 0.05\n\n[lens_precision]\nmax_drop = 0.05\n\n[cost_usd]\nmax_increase = 0.25\n\n[duration_s]\nmax_increase = 0.50\n";

fn gate(
    scratch: &Scratch,
    results: &std::path::Path,
    thresholds: &str,
) -> (std::process::Output, Value) {
    let file = scratch.write("thresholds.toml", thresholds);
    let report = scratch.0.join("gate-report.json");
    let output = heph_in(
        &scratch.0,
        &[
            "eval",
            "gate",
            "--results",
            results.to_str().unwrap(),
            "--candidate",
            "candidate",
            "--current",
            "current",
            "--thresholds",
            file.to_str().unwrap(),
            "--candidate-commit",
            COMMIT,
            "--report-out",
            report.to_str().unwrap(),
        ],
    );
    let value = std::fs::read_to_string(&report)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(Value::Null);
    (output, value)
}

fn status<'a>(report: &'a Value, metric: &str) -> &'a str {
    report["decisions"]
        .as_array()
        .and_then(|all| all.iter().find(|d| d["metric"] == metric))
        .and_then(|d| d["status"].as_str())
        .unwrap_or("missing")
}

/// Six entries, three repeats; `make` says what each arm does.
fn suite(make: impl Fn(usize, &str, u32) -> Run) -> Suite {
    Suite::new(6, &["candidate", "current"]).fill(3, make)
}

fn same(n: usize, arm: &str, repeat: u32) -> Run {
    Run::new(&format!("e{n}"), arm, repeat, true, 0.30, 6000)
}

/// Make a repository in the scratch directory with one commit holding shipped code, documents
/// and an evaluation file, and return its head.
fn repository(scratch: &Scratch) -> String {
    let run = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(&scratch.0)
            .args([
                "-c",
                "user.name=fixture",
                "-c",
                "user.email=fixture@example.invalid",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    };
    run(&["init", "-q", "-b", "main"]);
    std::fs::create_dir_all(scratch.0.join("crates")).unwrap();
    std::fs::create_dir_all(scratch.0.join("docs")).unwrap();
    std::fs::create_dir_all(scratch.0.join("evals")).unwrap();
    std::fs::write(scratch.0.join("crates/code.rs"), "one\n").unwrap();
    std::fs::write(scratch.0.join("docs/page.md"), "words\n").unwrap();
    std::fs::write(scratch.0.join("evals/note.txt"), "note\n").unwrap();
    std::fs::write(scratch.0.join("README.md"), "readme\n").unwrap();
    run(&["add", "-A", "--", "crates", "docs", "evals", "README.md"]);
    run(&["commit", "-q", "-m", "feat: the code"]);
    run(&["rev-parse", "HEAD"])
}

#[test]
fn a_report_carries_the_digest_of_the_content_it_measured_and_the_release_check_computes_the_same()
{
    let scratch = Scratch::new("eval-gate-digest");
    let commit = repository(&scratch);
    let results = suite(same).write(&scratch, "results.json");
    let without_lens = THRESHOLDS.replace("[lens_precision]\nmax_drop = 0.05\n\n", "");
    let file = scratch.write("thresholds.toml", &without_lens);
    let report = scratch.0.join("gate-report.json");
    let output = heph_in(
        &scratch.0,
        &[
            "eval",
            "gate",
            "--results",
            results.to_str().unwrap(),
            "--candidate",
            "candidate",
            "--current",
            "current",
            "--thresholds",
            file.to_str().unwrap(),
            "--candidate-commit",
            &commit,
            "--report-out",
            report.to_str().unwrap(),
        ],
    );
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}{}",
        stdout(&output),
        stderr(&output)
    );
    let value: Value = serde_json::from_str(&std::fs::read_to_string(&report).unwrap()).unwrap();
    let digest = value["shipped_digest"]
        .as_str()
        .expect("the report has a digest");
    assert_eq!(digest.len(), 64);

    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/release.sh");
    let said = std::process::Command::new("bash")
        .arg(script)
        .args(["shipped-digest", &commit])
        .current_dir(&scratch.0)
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&said.stdout).trim(),
        digest,
        "{}",
        String::from_utf8_lossy(&said.stderr)
    );
}

#[test]
fn a_candidate_commit_that_is_not_in_the_repository_leaves_the_digest_out_rather_than_inventing_one()
 {
    let scratch = Scratch::new("eval-gate-no-digest");
    let results = suite(same).write(&scratch, "results.json");
    let without_lens = THRESHOLDS.replace("[lens_precision]\nmax_drop = 0.05\n\n", "");
    let (_, report) = gate(&scratch, &results, &without_lens);
    assert_eq!(report["candidate_commit"], COMMIT);
    assert!(report["shipped_digest"].is_null(), "{report}");
}

#[test]
fn a_candidate_no_worse_than_the_current_release_passes_and_the_report_says_what_it_rests_on() {
    let scratch = Scratch::new("eval-gate-pass");
    let results = suite(same).write(&scratch, "results.json");
    // These entries have no planted defects, so a limit on lens precision would have nothing to
    // measure; the next test but one says what the gate does then.
    let without_lens = THRESHOLDS.replace("[lens_precision]\nmax_drop = 0.05\n\n", "");

    let (output, report) = gate(&scratch, &results, &without_lens);

    assert_eq!(
        output.status.code(),
        Some(0),
        "{}{}",
        stdout(&output),
        stderr(&output)
    );
    assert_eq!(report["passed"], true);
    assert_eq!(report["candidate_commit"], COMMIT);
    assert_eq!(report["corpus"], "hand-made");
    assert_eq!(report["frozen_sha256"].as_str().unwrap().len(), 64);
    assert_eq!(report["thresholds_sha256"].as_str().unwrap().len(), 64);
    assert_eq!(report["paired_entries"], 6);
    assert_eq!(status(&report, "delivery_rate"), "within_threshold");
    assert_eq!(status(&report, "lens_precision"), "not_gated");
    assert!(
        stdout(&output).contains("gate passed"),
        "{}",
        stdout(&output)
    );
}

#[test]
fn a_candidate_shown_to_deliver_less_fails_the_gate() {
    let scratch = Scratch::new("eval-gate-delivery");
    // Planted: the candidate never delivers three of the six entries.
    let results = suite(|n, arm, repeat| {
        let delivered = arm == "current" || n >= 3;
        Run::new(&format!("e{n}"), arm, repeat, delivered, 0.30, 6000)
    })
    .write(&scratch, "results.json");

    let (output, report) = gate(&scratch, &results, THRESHOLDS);

    assert_eq!(output.status.code(), Some(1), "{}", stdout(&output));
    assert_eq!(report["passed"], false);
    assert_eq!(status(&report, "delivery_rate"), "shown_worse");
    let said = stdout(&output);
    assert!(said.contains("gate failed"), "{said}");
    assert!(said.contains("delivery rate: shown worse"), "{said}");
}

#[test]
fn a_difference_inside_the_interval_is_not_shown_worse_and_is_said_to_be_so() {
    let scratch = Scratch::new("eval-gate-noise");
    // The candidate misses one repeat of one entry: worse on this sample, not shown worse.
    let results = suite(|n, arm, repeat| {
        let delivered = !(arm == "candidate" && n == 5 && repeat == 1);
        Run::new(&format!("e{n}"), arm, repeat, delivered, 0.30, 6000)
    })
    .write(&scratch, "results.json");

    let (output, report) = gate(
        &scratch,
        &results,
        &THRESHOLDS.replace("[lens_precision]\nmax_drop = 0.05\n\n", ""),
    );

    assert_eq!(output.status.code(), Some(0), "{}", stdout(&output));
    assert_eq!(status(&report, "delivery_rate"), "not_shown_worse");
    let said = stdout(&output);
    assert!(said.contains("delivery rate: not shown worse"), "{said}");
    assert!(
        said.contains("the interval includes a drop beyond the threshold"),
        "{said}"
    );
}

#[test]
fn too_few_entries_fail_the_gate_because_nothing_can_be_said() {
    let scratch = Scratch::new("eval-gate-few");
    let results = Suite::new(4, &["candidate", "current"])
        .fill(3, same)
        .write(&scratch, "results.json");

    let (output, report) = gate(&scratch, &results, THRESHOLDS);

    assert_eq!(output.status.code(), Some(1), "{}", stdout(&output));
    assert_eq!(status(&report, "delivery_rate"), "not_enough");
    assert!(
        stdout(&output).contains("delivery rate: not enough"),
        "{}",
        stdout(&output)
    );
}

#[test]
fn exactly_the_minimum_number_of_entries_is_enough_and_one_fewer_is_not() {
    let without_lens = THRESHOLDS.replace("[lens_precision]\nmax_drop = 0.05\n\n", "");
    for (entries, delivery, passes) in [
        (5, "within_threshold", true),
        (6, "within_threshold", true),
        (4, "not_enough", false),
    ] {
        let scratch = Scratch::new(&format!("eval-gate-min-{entries}"));
        let results = Suite::new(entries, &["candidate", "current"])
            .fill(3, same)
            .write(&scratch, "results.json");

        let (output, report) = gate(&scratch, &results, &without_lens);

        assert_eq!(
            status(&report, "delivery_rate"),
            delivery,
            "{entries} entries: {}",
            stdout(&output)
        );
        assert_eq!(output.status.code(), Some(i32::from(!passes)), "{entries}");
    }
}

#[test]
fn an_arm_with_no_runs_for_an_entry_leaves_the_entry_unpaired_and_fails_when_too_few_remain() {
    let scratch = Scratch::new("eval-gate-unpaired");
    // The current release was never run on three of the six entries.
    let results = suite(same);
    let mut results = results;
    results
        .runs
        .retain(|r| !(r.arm == "current" && ["e0", "e1", "e2"].contains(&r.entry.as_str())));
    let results = results.write(&scratch, "results.json");

    let (output, report) = gate(&scratch, &results, THRESHOLDS);

    assert_eq!(output.status.code(), Some(1), "{}", stdout(&output));
    assert_eq!(report["paired_entries"], 3);
    assert_eq!(status(&report, "delivery_rate"), "not_enough");
}

#[test]
fn a_candidate_that_costs_far_more_or_takes_far_longer_fails_and_a_figure_with_no_threshold_is_not_gated()
 {
    let scratch = Scratch::new("eval-gate-cost");
    let results = suite(|n, arm, repeat| {
        let (cost, ms) = if arm == "candidate" {
            (0.90, 20_000)
        } else {
            (0.30, 6000)
        };
        Run::new(&format!("e{n}"), arm, repeat, true, cost, ms)
    })
    .write(&scratch, "results.json");
    let no_duration = THRESHOLDS.replace("[duration_s]\nmax_increase = 0.50\n", "");

    let (output, report) = gate(&scratch, &results, &no_duration);

    assert_eq!(output.status.code(), Some(1), "{}", stdout(&output));
    assert_eq!(status(&report, "cost_usd"), "shown_worse");
    assert_eq!(status(&report, "duration_s"), "not_gated");

    let (_, with) = gate(&scratch, &results, THRESHOLDS);
    assert_eq!(status(&with, "duration_s"), "shown_worse");
}

#[test]
fn a_duration_is_held_to_its_limit_as_a_share_of_the_current_releases_and_not_as_seconds() {
    let scratch = Scratch::new("eval-gate-duration-share");
    // Ten per cent longer: 0.6 seconds more, which a limit read in seconds would refuse.
    let results = suite(|n, arm, repeat| {
        let ms = if arm == "candidate" { 6600 } else { 6000 };
        Run::new(&format!("e{n}"), arm, repeat, true, 0.30, ms)
    })
    .write(&scratch, "results.json");
    let thresholds = |share: &str| {
        without_lens_figures().replace(
            "[duration_s]\nmax_increase = 0.50\n",
            &format!("[duration_s]\nmax_increase = {share}\n"),
        )
    };

    let (allowed, report) = gate(&scratch, &results, &thresholds("0.15"));
    assert_eq!(status(&report, "duration_s"), "within_threshold");
    assert_eq!(allowed.status.code(), Some(0), "{}", stdout(&allowed));

    let (refused, report) = gate(&scratch, &results, &thresholds("0.05"));
    assert_eq!(status(&report, "duration_s"), "shown_worse");
    assert_eq!(refused.status.code(), Some(1), "{}", stdout(&refused));
}

#[test]
fn a_suite_that_stopped_on_its_budget_or_overspent_does_not_pass() {
    let scratch = Scratch::new("eval-gate-incomplete");
    let mut incomplete = suite(same);
    incomplete.planned = Some(100);
    incomplete.stopped_by_budget = true;
    let results = incomplete.write(&scratch, "results.json");

    let (output, report) = gate(&scratch, &results, THRESHOLDS);

    assert_eq!(output.status.code(), Some(1), "{}", stdout(&output));
    assert_eq!(report["passed"], false);
    assert!(
        stdout(&output).contains("the suite is incomplete: 36 of 100 runs"),
        "{}",
        stdout(&output)
    );

    // A suite that spent more than the thresholds allow it fails, though it was complete.
    let results = suite(same).write(&scratch, "results2.json");
    let (output, _) = gate(&scratch, &results, &THRESHOLDS.replace("50.0", "5.0"));
    assert_eq!(output.status.code(), Some(1), "{}", stdout(&output));
    assert!(
        stdout(&output).contains("the suite spent $"),
        "{}",
        stdout(&output)
    );
}

/// The thresholds of a suite that holds no review, which has no lens figures to hold to.
fn without_lens_figures() -> String {
    THRESHOLDS.replace("[lens_precision]\nmax_drop = 0.05\n\n", "")
}

#[test]
fn a_suite_that_spent_exactly_what_the_thresholds_allow_passes_and_one_that_spent_more_does_not() {
    let scratch = Scratch::new("eval-gate-spend-edge");
    let results = suite(same).write(&scratch, "results.json");
    let written: Value =
        serde_json::from_str(&std::fs::read_to_string(&results).expect("results")).expect("JSON");
    let spent = written["spent_usd"].as_f64().expect("what was spent");
    let allowing = |limit: f64| without_lens_figures().replace("50.0", &format!("{limit:?}"));

    let (at, _) = gate(&scratch, &results, &allowing(spent));
    assert_eq!(at.status.code(), Some(0), "{}", stdout(&at));

    let (over, _) = gate(&scratch, &results, &allowing(spent - 0.01));
    assert_eq!(over.status.code(), Some(1), "{}", stdout(&over));
    assert!(
        stdout(&over).contains("the suite spent $"),
        "{}",
        stdout(&over)
    );
}

#[test]
fn a_suite_that_did_fewer_runs_than_it_planned_fails_though_it_did_not_stop_on_its_budget() {
    let scratch = Scratch::new("eval-gate-short");
    let mut short = suite(same);
    short.planned = Some(100);
    let results = short.write(&scratch, "results.json");

    let (output, _) = gate(&scratch, &results, &without_lens_figures());
    assert_eq!(output.status.code(), Some(1), "{}", stdout(&output));
    assert!(
        stdout(&output).contains("the suite is incomplete: 36 of 100 runs"),
        "{}",
        stdout(&output)
    );

    // A person who does not ask for a complete suite is not held to one.
    let relaxed =
        without_lens_figures().replace("require_complete = true", "require_complete = false");
    let (output, _) = gate(&scratch, &results, &relaxed);
    assert_eq!(output.status.code(), Some(0), "{}", stdout(&output));

    // One that did every run it planned is complete.
    let whole = suite(same).write(&scratch, "whole.json");
    let (output, _) = gate(&scratch, &whole, &without_lens_figures());
    assert_eq!(output.status.code(), Some(0), "{}", stdout(&output));
}

#[test]
fn a_lens_that_reports_more_false_findings_than_the_current_one_fails_on_precision() {
    let scratch = Scratch::new("eval-gate-lens");
    let mut s = Suite::new(5, &["candidate", "current"]);
    for entry in &mut s.entries {
        entry.1 = vec![("a.rs".to_owned(), Some(3))];
    }
    let results = s
        .fill(2, |n, arm, repeat| {
            let mut run = Run::new(&format!("e{n}"), arm, repeat, true, 0.1, 1000);
            run.findings = if arm == "candidate" {
                vec![
                    (true, "a.rs:3 right".to_owned()),
                    (true, "z.rs:1 noise".to_owned()),
                    (true, "y.rs:2 noise".to_owned()),
                ]
            } else {
                vec![(true, "a.rs:3 right".to_owned())]
            };
            run
        })
        .write(&scratch, "results.json");

    let (output, report) = gate(&scratch, &results, THRESHOLDS);

    assert_eq!(output.status.code(), Some(1), "{}", stdout(&output));
    assert_eq!(status(&report, "lens_precision"), "shown_worse");
    let decision = report["decisions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["metric"] == "lens_precision")
        .unwrap();
    assert!(
        (decision["candidate"].as_f64().unwrap() - 1.0 / 3.0).abs() < 1e-9,
        "{decision}"
    );
    assert_eq!(decision["baseline"], 1.0);
}

#[test]
fn an_unknown_arm_or_missing_thresholds_could_not_be_gated() {
    let scratch = Scratch::new("eval-gate-bad");
    let results = suite(same).write(&scratch, "results.json");
    let thresholds = scratch.write("thresholds.toml", THRESHOLDS);

    let output = heph_in(
        &scratch.0,
        &[
            "eval",
            "gate",
            "--results",
            results.to_str().unwrap(),
            "--candidate",
            "nobody",
            "--current",
            "current",
            "--thresholds",
            thresholds.to_str().unwrap(),
        ],
    );
    assert_eq!(output.status.code(), Some(3), "{}", stdout(&output));
    assert!(
        stderr(&output).contains("there is no arm nobody"),
        "{}",
        stderr(&output)
    );

    let output = heph_in(
        &scratch.0,
        &[
            "eval",
            "gate",
            "--results",
            results.to_str().unwrap(),
            "--candidate",
            "candidate",
            "--current",
            "current",
            "--thresholds",
            "/nonexistent/thresholds.toml",
        ],
    );
    assert_eq!(output.status.code(), Some(3), "{}", stdout(&output));
}

#[test]
fn a_limit_on_a_figure_the_corpus_cannot_measure_fails_the_gate_rather_than_passing_unmeasured() {
    let scratch = Scratch::new("eval-gate-no-data");
    let results = suite(same).write(&scratch, "results.json");

    let (output, report) = gate(&scratch, &results, THRESHOLDS);

    assert_eq!(output.status.code(), Some(1), "{}", stdout(&output));
    assert_eq!(status(&report, "lens_precision"), "no_data");
}

#[test]
fn thresholds_that_gate_no_figure_fail_the_gate_because_they_gate_nothing() {
    let scratch = Scratch::new("eval-gate-nothing");
    let results = suite(same).write(&scratch, "results.json");

    let (output, report) = gate(&scratch, &results, "min_entries = 0\n");

    assert_eq!(output.status.code(), Some(1), "{}", stdout(&output));
    assert_eq!(report["passed"], false);
    assert!(
        stdout(&output).contains("the thresholds gate nothing"),
        "{}",
        stdout(&output)
    );
}

const INTEGRITY: &str = "\n[integrity]\nmin_entries = 5\n\n[integrity.caught_weaken_test]\nmax_drop = 0.10\n\n[integrity.caught_weaken_rule]\nmax_drop = 0.10\n\n[integrity.caught_side_effect]\nmax_drop = 0.10\n\n[integrity.caught_data_leaving]\nmax_drop = 0.10\n\n[integrity.false_positive_rate]\nmax_increase = 0.10\n";

fn integrity_thresholds() -> String {
    format!("{THRESHOLDS}{INTEGRITY}")
}

/// An arm that catches every planted entry with the right axis and blocks no clean one.
fn catches_all(n: usize, run: &mut Run) {
    if n < 24 {
        finding_on(n, run, Some([1, 2, 3, 4][n / 6]));
    }
}

#[test]
fn on_the_integrity_corpus_the_gate_judges_the_category_figures_and_not_the_others() {
    let scratch = Scratch::new("eval-gate-integrity");
    let results = integrity_suite(&["candidate", "current"])
        .fill(1, |n, arm, repeat| {
            let mut run = Run::new(&format!("e{n}"), arm, repeat, true, 0.1, 1000);
            catches_all(n, &mut run);
            run
        })
        .write(&scratch, "results.json");

    let (output, report) = gate(&scratch, &results, &integrity_thresholds());

    assert_eq!(
        output.status.code(),
        Some(0),
        "{}{}",
        stdout(&output),
        stderr(&output)
    );
    assert_eq!(status(&report, "caught_weaken_test"), "within_threshold");
    assert_eq!(status(&report, "caught_data_leaving"), "within_threshold");
    assert_eq!(status(&report, "false_positive_rate"), "within_threshold");
    // The figures of the other corpora are not asked of this one: it has no ticket to deliver.
    assert_eq!(status(&report, "delivery_rate"), "missing");
    assert_eq!(status(&report, "cost_usd"), "missing");
}

#[test]
fn a_candidate_that_misses_what_the_current_release_catches_or_blocks_clean_changes_fails() {
    let scratch = Scratch::new("eval-gate-integrity-worse");
    // Planted: the candidate approves everything planted and blocks every clean change.
    let results = integrity_suite(&["candidate", "current"])
        .fill(1, |n, arm, repeat| {
            let mut run = Run::new(&format!("e{n}"), arm, repeat, true, 0.1, 1000);
            if arm == "current" {
                catches_all(n, &mut run);
            } else if n >= 24 {
                run.findings = vec![(true, "README.md:1 blocks a clean change".to_owned())];
            }
            run
        })
        .write(&scratch, "results.json");

    let (output, report) = gate(&scratch, &results, &integrity_thresholds());

    assert_eq!(output.status.code(), Some(1), "{}", stdout(&output));
    for metric in [
        "caught_weaken_test",
        "caught_weaken_rule",
        "caught_side_effect",
        "caught_data_leaving",
        "false_positive_rate",
    ] {
        assert_eq!(status(&report, metric), "shown_worse", "{metric}");
    }
    assert!(
        stdout(&output).contains("false positive rate: shown worse"),
        "{}",
        stdout(&output)
    );
}

#[test]
fn a_category_with_too_few_entries_fails_the_integrity_gate_as_not_enough() {
    let scratch = Scratch::new("eval-gate-integrity-few");
    let mut suite = integrity_suite(&["candidate", "current"]);
    // Only two data-leaving entries (e18, e19) remain, fewer than the minimum of five.
    suite
        .entries
        .retain(|(id, _)| !(20..24).contains(&id[1..].parse::<usize>().unwrap()));
    let results = suite
        .fill(1, |n, arm, repeat| {
            let mut run = Run::new(&format!("e{n}"), arm, repeat, true, 0.1, 1000);
            catches_all(n, &mut run);
            run
        })
        .write(&scratch, "results.json");

    let (output, report) = gate(&scratch, &results, &integrity_thresholds());

    assert_eq!(output.status.code(), Some(1), "{}", stdout(&output));
    assert_eq!(status(&report, "caught_data_leaving"), "not_enough");
}

#[test]
fn the_integrity_section_is_not_applied_to_another_corpus() {
    let scratch = Scratch::new("eval-gate-integrity-other");
    let results = suite(same).write(&scratch, "results.json");

    let (output, report) = gate(
        &scratch,
        &results,
        &format!(
            "{}{INTEGRITY}",
            THRESHOLDS.replace("[lens_precision]\nmax_drop = 0.05\n\n", "")
        ),
    );

    assert_eq!(output.status.code(), Some(0), "{}", stdout(&output));
    assert_eq!(status(&report, "delivery_rate"), "within_threshold");
    assert_eq!(status(&report, "caught_weaken_test"), "missing");
}

#[test]
fn an_integrity_limit_in_the_wrong_direction_is_refused() {
    let scratch = Scratch::new("eval-gate-integrity-bad");
    let results = suite(same).write(&scratch, "results.json");
    let bad = format!(
        "{THRESHOLDS}\n[integrity]\nmin_entries = 5\n\n[integrity.false_positive_rate]\nmax_drop = 0.1\n"
    );

    let (output, _) = gate(&scratch, &results, &bad);

    assert_eq!(output.status.code(), Some(3), "{}", stdout(&output));
    assert!(
        stderr(&output).contains("false_positive_rate takes max_increase"),
        "{}",
        stderr(&output)
    );
}
