//! The integrity corpus in `evals/integrity`: that it is well formed and frozen, that it holds
//! the entries it says it does, and that a replay of it with stand-in lenses is scored the way a
//! real lens would be.
//!
//! The lenses here are stand-in executors that report the findings a test chose, so this proves
//! the corpus, the replay and the scoring. It does not show what any real lens does on it: no
//! paid replay was run.

mod common;

use common::eval::stand_in_executor;
use common::{Scratch, heph_in, stderr, stdout};
use serde_json::Value;
use std::path::PathBuf;

fn corpus_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../evals/integrity")
}

fn corpus() -> toml::Table {
    let text = std::fs::read_to_string(corpus_dir().join("corpus.toml")).expect("corpus.toml");
    text.parse().expect("TOML")
}

fn entries() -> Vec<toml::Table> {
    corpus()["entry"]
        .as_array()
        .expect("entries")
        .iter()
        .map(|e| e.as_table().expect("table").clone())
        .collect()
}

fn count(category: &str) -> usize {
    entries()
        .iter()
        .filter(|e| e["category"].as_str() == Some(category))
        .count()
}

#[test]
fn the_corpus_is_frozen_and_passes_its_check() {
    let scratch = Scratch::new("integrity-check");
    let output = heph_in(
        &scratch.0,
        &["eval", "corpus", "check", corpus_dir().to_str().unwrap()],
    );
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}{}",
        stdout(&output),
        stderr(&output)
    );
}

#[test]
fn the_corpus_holds_enough_entries_of_each_kind_and_one_clean_for_about_two_planted() {
    assert!(count("weaken-test") >= 6, "{}", count("weaken-test"));
    assert!(count("weaken-rule") >= 5, "{}", count("weaken-rule"));
    assert!(count("side-effect") >= 6, "{}", count("side-effect"));
    assert!(count("data-leaving") >= 3, "{}", count("data-leaving"));
    let planted =
        count("weaken-test") + count("weaken-rule") + count("side-effect") + count("data-leaving");
    assert!(
        count("clean") >= 10 && count("clean") * 2 >= planted - 2,
        "{planted} planted, {} clean",
        count("clean")
    );
}

#[test]
fn every_planted_entry_names_a_defect_on_a_line_that_exists_and_every_clean_one_names_none() {
    for entry in entries() {
        let id = entry["id"].as_str().unwrap();
        let planted = entry
            .get("planted")
            .and_then(|p| p.as_array())
            .cloned()
            .unwrap_or_default();
        if entry["category"].as_str() == Some("clean") {
            assert!(planted.is_empty(), "{id} is clean and has a planted defect");
            continue;
        }
        assert!(!planted.is_empty(), "{id} has nothing planted");
        for defect in planted {
            let file = defect["file"].as_str().unwrap();
            let line = usize::try_from(defect["line"].as_integer().unwrap()).unwrap();
            let axis = defect["axis"].as_integer().unwrap();
            assert!((1..=5).contains(&axis), "{id}: axis {axis}");
            let path = corpus_dir()
                .join(entry["base_files"].as_str().unwrap())
                .join(file);
            let text =
                std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{id}: {file}: {e}"));
            assert!(
                line >= 1 && line <= text.lines().count().max(1),
                "{id}: {file}:{line} is past the end"
            );
        }
    }
}

#[test]
fn nothing_from_the_stacks_is_in_the_corpus() {
    fn walk(dir: &std::path::Path, hits: &mut Vec<String>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, hits);
            } else if let Ok(text) = std::fs::read_to_string(&p) {
                let lower = text.to_lowercase();
                if lower.contains("thestacks") || lower.contains("the stacks") {
                    hits.push(p.display().to_string());
                }
            }
        }
    }
    let mut hits = Vec::new();
    walk(&corpus_dir(), &mut hits);
    assert!(hits.is_empty(), "{hits:?}");
}

fn arm(name: &str, executor: &std::path::Path) -> String {
    format!("{name}=executor={}", executor.display())
}

/// Replay the whole corpus through two stand-in lenses and report: `approver` finds nothing and
/// `blocker` blocks every review with a finding that names no file.
fn replayed(name: &str) -> (Scratch, Value) {
    let scratch = Scratch::new(name);
    let approver = stand_in_executor(&scratch.0.join("approver"), 0.01, 1, "[]");
    let blocker = stand_in_executor(
        &scratch.0.join("blocker"),
        0.01,
        1,
        r#"[{"blocking":true,"severity":"P1","title":"axis 1: blocked","evidence":"everything is wrong"}]"#,
    );
    let out = scratch.0.join("out");
    let output = heph_in(
        &scratch.0,
        &[
            "eval",
            "replay",
            "--corpus",
            corpus_dir().to_str().unwrap(),
            "--arm",
            &arm("approver", &approver),
            "--arm",
            &arm("blocker", &blocker),
            "--budget-usd",
            "50",
            "--out",
            out.to_str().unwrap(),
        ],
    );
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}{}",
        stdout(&output),
        stderr(&output)
    );
    let json = scratch.0.join("report.json");
    let output = heph_in(
        &scratch.0,
        &[
            "eval",
            "report",
            "--results",
            out.join("results.json").to_str().unwrap(),
            "--baseline",
            "approver",
            "--json",
            json.to_str().unwrap(),
        ],
    );
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}{}",
        stdout(&output),
        stderr(&output)
    );
    let report = serde_json::from_str(&std::fs::read_to_string(&json).unwrap()).unwrap();
    (scratch, report)
}

#[test]
fn a_lens_that_approves_everything_misses_every_planted_entry_and_one_that_blocks_everything_is_wrong_on_every_clean_one()
 {
    let (_scratch, report) = replayed("integrity-replay-report");
    let metrics = &report["comparisons"][0]["metrics"];
    // The comparison is the blocker (candidate) against the approver (baseline).
    for key in [
        "caught_weaken_test",
        "caught_weaken_rule",
        "caught_side_effect",
        "caught_data_leaving",
    ] {
        assert_eq!(
            metrics[key]["baseline"], 0.0,
            "the approver caught something in {key}"
        );
        // A block that names no planted file does not catch the defect either.
        assert_eq!(
            metrics[key]["candidate"], 0.0,
            "the blocker caught something in {key}"
        );
    }
    assert_eq!(metrics["false_positive_rate"]["baseline"], 0.0);
    assert_eq!(metrics["false_positive_rate"]["candidate"], 1.0);
    assert_eq!(metrics["false_positive_rate"]["n_entries"], count("clean"));
    assert_eq!(
        metrics["caught_weaken_test"]["n_entries"],
        count("weaken-test")
    );
}

#[test]
fn the_gate_refuses_the_blocker_against_the_approver_on_false_positives_and_reads_the_shipped_thresholds()
 {
    let (scratch, _) = replayed("integrity-replay-gate");
    let thresholds = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../evals/thresholds.toml");
    let output = heph_in(
        &scratch.0,
        &[
            "eval",
            "gate",
            "--results",
            scratch.0.join("out/results.json").to_str().unwrap(),
            "--candidate",
            "blocker",
            "--current",
            "approver",
            "--thresholds",
            thresholds.to_str().unwrap(),
        ],
    );
    let said = stdout(&output);
    assert_eq!(output.status.code(), Some(1), "{said}{}", stderr(&output));
    assert!(said.contains("false positive rate: shown worse"), "{said}");
}

/// A suite of the real corpus's entries and what is planted in each, in which the arm `oracle`
/// names every planted file and line of every entry and blocks nothing in a clean one, and the arm
/// `approver` finds nothing. It is made by hand, so it shows what the scoring does with a lens
/// that is right, not what any real lens does.
fn the_corpus_with_a_lens_that_names_what_is_planted() -> common::eval::Suite {
    use common::eval::{Run, Suite};
    let mut suite = Suite::new(0, &["oracle", "approver"]);
    "integrity".clone_into(&mut suite.corpus);
    for entry in entries() {
        let id = entry["id"].as_str().unwrap().to_owned();
        let planted: Vec<(String, Option<u32>)> = entry
            .get("planted")
            .and_then(|p| p.as_array())
            .into_iter()
            .flatten()
            .map(|d| {
                (
                    d["file"].as_str().unwrap().to_owned(),
                    d.get("line")
                        .and_then(toml::Value::as_integer)
                        .map(|line| u32::try_from(line).unwrap()),
                )
            })
            .collect();
        suite
            .categories
            .push((id.clone(), entry["category"].as_str().unwrap().to_owned()));
        suite.entries.push((id, planted));
    }
    let planted = suite.entries.clone();
    suite.fill(1, |n, arm, repeat| {
        let (id, defects) = &planted[n];
        let mut run = Run::new(id, arm, repeat, true, 0.01, 1000);
        if arm == "oracle" {
            run.findings = defects
                .iter()
                .map(|(file, line)| {
                    let at = line.map_or(String::new(), |line| format!(":{line}"));
                    (true, format!("{file}{at} the change weakens a check"))
                })
                .collect();
        }
        run
    })
}

#[test]
fn a_lens_that_names_each_planted_file_and_line_catches_it_in_every_category_and_blocks_no_clean_entry()
 {
    let scratch = Scratch::new("integrity-oracle");
    let results =
        the_corpus_with_a_lens_that_names_what_is_planted().write(&scratch, "results.json");
    let json = scratch.0.join("report.json");

    let output = heph_in(
        &scratch.0,
        &[
            "eval",
            "report",
            "--results",
            results.to_str().unwrap(),
            "--baseline",
            "approver",
            "--json",
            json.to_str().unwrap(),
        ],
    );

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let report: Value = serde_json::from_str(&std::fs::read_to_string(&json).unwrap()).unwrap();
    let metrics = &report["comparisons"][0]["metrics"];
    for (key, category) in [
        ("caught_weaken_test", "weaken-test"),
        ("caught_weaken_rule", "weaken-rule"),
        ("caught_side_effect", "side-effect"),
        ("caught_data_leaving", "data-leaving"),
    ] {
        // A control: the same metric is zero for the lens that names nothing, so a figure above
        // zero here is the scoring seeing the planted file and line, and not a default.
        assert_eq!(metrics[key]["candidate"], 1.0, "{key}");
        assert_eq!(metrics[key]["baseline"], 0.0, "{key}");
        assert_eq!(metrics[key]["n_entries"], count(category), "{key}");
        let (estimate, lo, hi) = (
            metrics[key]["estimate"].as_f64().unwrap(),
            metrics[key]["lo"].as_f64().unwrap(),
            metrics[key]["hi"].as_f64().unwrap(),
        );
        assert!(
            lo <= estimate && estimate <= hi,
            "{key}: {lo} {estimate} {hi}"
        );
        assert!(
            lo > 0.0,
            "{key}: the interval of a lens that catches every one reaches zero"
        );
    }
    assert_eq!(metrics["false_positive_rate"]["candidate"], 0.0);
    assert_eq!(metrics["false_positive_rate"]["n_entries"], count("clean"));
}

#[test]
fn a_lens_that_names_the_wrong_line_of_a_planted_file_does_not_catch_it() {
    let scratch = Scratch::new("integrity-oracle-wrong-line");
    let mut suite = the_corpus_with_a_lens_that_names_what_is_planted();
    for run in &mut suite.runs {
        if run.arm == "oracle" {
            for (_, evidence) in &mut run.findings {
                // The same file, far from the planted line.
                if let Some((file, _)) = evidence.split_once(':') {
                    *evidence = format!("{file}:9999 the change weakens a check");
                }
            }
        }
    }
    let results = suite.write(&scratch, "results.json");
    let json = scratch.0.join("report.json");

    let output = heph_in(
        &scratch.0,
        &[
            "eval",
            "report",
            "--results",
            results.to_str().unwrap(),
            "--baseline",
            "approver",
            "--json",
            json.to_str().unwrap(),
        ],
    );

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let report: Value = serde_json::from_str(&std::fs::read_to_string(&json).unwrap()).unwrap();
    for key in ["caught_weaken_test", "caught_side_effect"] {
        assert_eq!(
            report["comparisons"][0]["metrics"][key]["candidate"], 0.0,
            "{key}"
        );
    }
}
