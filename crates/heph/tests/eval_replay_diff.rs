//! A replayed review is of a diff: what a stand-in agent that reads only the diff finds, what one
//! that reads nothing finds, that a replay leaves the corpus as it was, and that a run's result
//! says what it was of.
//!
//! The agents are stand-ins that report what the test chose, so this proves what the replay puts
//! in front of a review and how it is scored, not what a real agent does with it: no paid replay
//! was run.

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use common::eval::review_stand_in;
use common::{Scratch, heph_in, stderr, stdout};
use serde_json::Value;

fn corpus_dir(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../evals")
        .join(name)
}

fn snapshot(directory: &Path, into: &mut BTreeMap<PathBuf, Vec<u8>>) {
    for entry in std::fs::read_dir(directory).expect("a directory").flatten() {
        let path = entry.path();
        if path.is_dir() {
            snapshot(&path, into);
        } else {
            into.insert(path.clone(), std::fs::read(&path).expect("a file"));
        }
    }
}

const REVIEWS: [&str; 6] = ["r-1", "r-2", "r-3", "r-4", "r-5", "r-6"];

struct Replayed {
    scratch: Scratch,
    results: Value,
    report: Value,
    /// What `heph eval report` printed.
    text: String,
}

/// Replay the synthetic review entries through an agent that reads the diff and one that reads
/// nothing, and report.
fn replayed(name: &str) -> Replayed {
    let scratch = Scratch::new(name);
    let reader = review_stand_in(&scratch.0.join("reader"), true);
    let blind = review_stand_in(&scratch.0.join("blind"), false);
    let out = scratch.0.join("out");
    let corpus = corpus_dir("synthetic");
    let mut args = vec![
        "eval".to_owned(),
        "replay".to_owned(),
        "--corpus".to_owned(),
        corpus.display().to_string(),
        "--arm".to_owned(),
        format!("reader=executor={}", reader.display()),
        "--arm".to_owned(),
        format!("blind=executor={}", blind.display()),
        "--budget-usd".to_owned(),
        "5".to_owned(),
        "--out".to_owned(),
        out.display().to_string(),
    ];
    for id in REVIEWS {
        args.push("--only".to_owned());
        args.push(id.to_owned());
    }
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let output = heph_in(&scratch.0, &args);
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
            &out.join("results.json").display().to_string(),
            "--baseline",
            "blind",
            "--json",
            &json.display().to_string(),
        ],
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let results = serde_json::from_str(&scratch.read("out/results.json")).expect("results");
    let report = serde_json::from_str(&scratch.read("report.json")).expect("report");
    let text = stdout(&output);
    Replayed {
        scratch,
        results,
        report,
        text,
    }
}

#[test]
fn an_agent_that_reads_only_the_diff_finds_the_planted_defects_and_one_that_reads_nothing_finds_none()
 {
    let replayed = replayed("replay-diff-agents");
    let metrics = &replayed.report["comparisons"][0]["metrics"];
    assert_eq!(metrics["lens_recall"]["candidate"], 1.0, "{metrics}");
    assert_eq!(metrics["lens_recall"]["baseline"], 0.0, "{metrics}");

    // What the reader was shown is a diff that adds the planted lines.
    let diff = std::fs::read_to_string(replayed.scratch.0.join("reader/diff-1.txt")).unwrap();
    assert!(diff.contains("+++ b/src/pay.py"), "{diff}");
}

#[test]
fn a_run_of_a_review_says_it_was_of_a_diff() {
    let replayed = replayed("replay-diff-record");
    let runs = replayed.results["runs"].as_array().expect("runs");
    assert_eq!(runs.len(), 12);
    assert!(
        runs.iter().all(|run| run["review_of"] == "diff"),
        "{runs:?}"
    );
    assert!(
        replayed.text.contains("reviews: of a diff"),
        "{}",
        replayed.text
    );
}

#[test]
fn a_replay_leaves_the_corpus_as_it_was() {
    let corpus = corpus_dir("synthetic");
    let mut before = BTreeMap::new();
    snapshot(&corpus, &mut before);
    let _replayed = replayed("replay-diff-untouched");
    let mut after = BTreeMap::new();
    snapshot(&corpus, &mut after);
    assert_eq!(before, after, "the corpus changed under a replay");
    let scratch = Scratch::new("replay-diff-untouched-check");
    let output = heph_in(
        &scratch.0,
        &["eval", "corpus", "check", &corpus.display().to_string()],
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
}
