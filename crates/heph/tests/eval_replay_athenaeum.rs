//! An arm may be a whole Athenaeum checkout: the skills, the lock that names them and the lens of
//! each review come from a directory, and the corpus is as it was.
//!
//! The executors are stand-ins that keep what they were given, so this proves what the replay
//! puts in front of a run (the files of a clone, the lens text, the diff a review reads) and how
//! the arm is recorded. It does not prove what a real agent does with a skill or a lens: no paid
//! replay was run.

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use common::eval::{frozen_corpus, review_stand_in, stand_in_executor, starts};
use common::{Scratch, heph_in, stderr, stdout};
use serde_json::Value;

fn s(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn synthetic() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../evals/synthetic")
}

/// An Athenaeum checkout as a directory holds one: skills, packs and files that are neither.
fn checkout(scratch: &Scratch, name: &str, scope: &str, lens: &str) -> PathBuf {
    scratch.write(
        &format!("{name}/skills/scope/SKILL.md"),
        &format!("# Scope\n{scope}\n"),
    );
    scratch.write(
        &format!("{name}/skills/scope/reference.md"),
        &format!("reference of {scope}\n"),
    );
    scratch.write(&format!("{name}/skills/review/SKILL.md"), "# Review\n");
    scratch.write(&format!("{name}/skills/README.md"), "not a skill\n");
    scratch.write(&format!("{name}/packs/python/review.md"), lens);
    scratch.0.join(name)
}

fn replay(scratch: &Scratch, args: &[String]) -> std::process::Output {
    let mut all = vec!["eval".to_owned(), "replay".to_owned()];
    all.extend_from_slice(args);
    let refs: Vec<&str> = all.iter().map(String::as_str).collect();
    heph_in(&scratch.0, &refs)
}

fn results(scratch: &Scratch, out: &str) -> Value {
    serde_json::from_str(&scratch.read(&format!("{out}/results.json"))).expect("results JSON")
}

fn arguments(corpus: &Path, out: &Path, arms: &[String], more: &[&str]) -> Vec<String> {
    let mut args = vec![
        "--corpus".to_owned(),
        s(corpus),
        "--budget-usd".to_owned(),
        "5".to_owned(),
        "--out".to_owned(),
        s(out),
    ];
    for arm in arms {
        args.push("--arm".to_owned());
        args.push(arm.clone());
    }
    args.extend(more.iter().map(|m| (*m).to_owned()));
    args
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

fn git(directory: &Path, args: &[&str]) -> String {
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(directory)
        .args(args)
        .output()
        .expect("git runs");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn workload(scratch: &Scratch, directory: &str, n: usize) -> Value {
    serde_json::from_str(&scratch.read(&format!("{directory}/workload-{n}.json")))
        .expect("a workload")
}

#[test]
fn an_arm_that_is_an_athenaeum_checkout_gives_its_run_that_checkouts_skills_and_a_lock_naming_them()
{
    let scratch = Scratch::new("athenaeum-arm-skills");
    let corpus = frozen_corpus(&scratch, "c", &["Make a"]);
    let executor = stand_in_executor(&scratch.0.join("x"), 0.1, 1, "[]");
    let old = checkout(&scratch, "old", "the old scope", "old lens\n");
    let new = checkout(&scratch, "new", "the new scope", "new lens\n");
    let exec = format!("executor={}", executor.display());

    let output = replay(
        &scratch,
        &arguments(
            &corpus,
            &scratch.0.join("out"),
            &[
                format!("candidate={exec},athenaeum={}", new.display()),
                format!("current={exec},athenaeum={}", old.display()),
            ],
            &[],
        ),
    );

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(starts(&scratch.0.join("x")), 2);
    let runs = results(&scratch, "out");
    let seen: Vec<(String, String)> = (1..=2)
        .map(|n| {
            (
                scratch.read(&format!("x/skill-{n}.txt")),
                scratch.read(&format!("x/lock-{n}.txt")),
            )
        })
        .collect();
    assert!(
        seen.iter()
            .any(|(skill, _)| skill.contains("the new scope")),
        "{seen:?}"
    );
    assert!(
        seen.iter()
            .any(|(skill, _)| skill.contains("the old scope")),
        "{seen:?}"
    );
    for (_, lock) in &seen {
        // The lock names the skills the checkout holds, and not a file that is not one.
        assert!(
            lock.contains("\"review\"") && lock.contains("\"scope\""),
            "{lock}"
        );
        assert!(!lock.contains("README"), "{lock}");
    }
    assert_eq!(runs["runs"].as_array().expect("runs").len(), 2);
}

#[test]
fn a_skills_other_files_come_too_and_what_the_fixture_held_there_is_replaced() {
    let scratch = Scratch::new("athenaeum-arm-whole-skill");
    let corpus = frozen_corpus(&scratch, "c", &["Make a"]);
    let executor = stand_in_executor(&scratch.0.join("x"), 0.1, 1, "[]");
    let checkout = checkout(&scratch, "a", "scope text", "lens\n");

    let output = replay(
        &scratch,
        &arguments(
            &corpus,
            &scratch.0.join("out"),
            &[format!(
                "a=executor={},athenaeum={}",
                executor.display(),
                checkout.display()
            )],
            &[],
        ),
    );

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let source = scratch.read("x/source-1.txt");
    let kept = git(
        Path::new(source.trim()),
        &["show", "HEAD:.athenaeum/skills/scope/reference.md"],
    );
    assert_eq!(kept, "reference of scope text\n");
    let listing = git(
        Path::new(source.trim()),
        &["ls-tree", "-r", "--name-only", "HEAD", ".athenaeum"],
    );
    assert!(!listing.contains("README"), "{listing}");
    assert!(listing.contains(".athenaeum/manifest.toml"), "{listing}");
}

#[test]
fn a_review_is_given_the_lens_of_the_checkout_and_the_corpus_lens_is_not_read() {
    let scratch = Scratch::new("athenaeum-arm-lens");
    let executor = stand_in_executor(&scratch.0.join("x"), 0.1, 1, "[]");
    let old = checkout(&scratch, "old", "s", "THE LENS OF THE OLD RELEASE\n");
    let new = checkout(&scratch, "new", "s", "THE LENS OF THE CANDIDATE\n");
    let exec = format!("executor={}", executor.display());

    let output = replay(
        &scratch,
        &arguments(
            &synthetic(),
            &scratch.0.join("out"),
            &[
                format!("candidate={exec},athenaeum={}", new.display()),
                format!("current={exec},athenaeum={}", old.display()),
            ],
            &["--only", "r-1"],
        ),
    );

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let lenses: Vec<String> = (1..=2)
        .map(|n| {
            workload(&scratch, "x", n)["review"]["lensDocument"]
                .as_str()
                .expect("a lens")
                .to_owned()
        })
        .collect();
    assert!(
        lenses.contains(&"THE LENS OF THE CANDIDATE\n".to_owned()),
        "{lenses:?}"
    );
    assert!(
        lenses.contains(&"THE LENS OF THE OLD RELEASE\n".to_owned()),
        "{lenses:?}"
    );
}

#[test]
fn an_arm_without_the_key_is_given_the_corpus_lens_as_it_always_was() {
    let scratch = Scratch::new("athenaeum-arm-absent");
    let executor = stand_in_executor(&scratch.0.join("x"), 0.1, 1, "[]");

    let output = replay(
        &scratch,
        &arguments(
            &synthetic(),
            &scratch.0.join("out"),
            &[format!("a=executor={}", executor.display())],
            &["--only", "r-1"],
        ),
    );

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let lens = workload(&scratch, "x", 1)["review"]["lensDocument"]
        .as_str()
        .expect("a lens")
        .to_owned();
    let corpus_lens = std::fs::read_to_string(synthetic().join("lens/python.md")).expect("a lens");
    assert_eq!(lens, corpus_lens);
    let source = scratch.read("x/source-1.txt");
    assert!(
        !std::path::Path::new(source.trim())
            .join(".athenaeum/skills")
            .exists(),
        "no skill is added to an arm that names no checkout"
    );
}

#[test]
fn the_diff_a_review_reads_is_the_corpus_change_and_not_the_skills_of_the_checkout() {
    let scratch = Scratch::new("athenaeum-arm-diff");
    let reader = review_stand_in(&scratch.0.join("reader"), true);
    let a = checkout(&scratch, "a", "scope a", "lens a\n");
    let b = checkout(&scratch, "b", "scope b", "lens b\n");
    let exec = format!("executor={}", reader.display());

    let output = replay(
        &scratch,
        &arguments(
            &synthetic(),
            &scratch.0.join("out"),
            &[
                format!("a={exec},athenaeum={}", a.display()),
                format!("b={exec},athenaeum={}", b.display()),
            ],
            &["--only", "r-1"],
        ),
    );

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let diffs: Vec<String> = (1..=2)
        .map(|n| scratch.read(&format!("reader/diff-{n}.txt")))
        .collect();
    for diff in &diffs {
        assert!(
            diff.contains("src/pay.py"),
            "the planted file is changed: {diff}"
        );
        assert!(
            !diff.contains(".athenaeum"),
            "a skill is not part of what the lens reviews: {diff}"
        );
    }
    assert_eq!(diffs[0], diffs[1], "both arms review the same change");
}

#[test]
fn the_skills_are_in_the_base_and_the_head_of_a_review_so_origin_main_is_not_the_corpus_alone() {
    let scratch = Scratch::new("athenaeum-arm-review-repo");
    let executor = stand_in_executor(&scratch.0.join("x"), 0.1, 1, "[]");
    let a = checkout(&scratch, "a", "scope a", "lens a\n");

    let output = replay(
        &scratch,
        &arguments(
            &synthetic(),
            &scratch.0.join("out"),
            &[format!(
                "a=executor={},athenaeum={}",
                executor.display(),
                a.display()
            )],
            &["--only", "r-1"],
        ),
    );

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let source = scratch.read("x/source-1.txt");
    let source = Path::new(source.trim());
    let commit = workload(&scratch, "x", 1)["repository"]["baseCommit"]
        .as_str()
        .expect("a commit")
        .to_owned();
    let head = git(
        source,
        &[
            "show",
            &format!("{commit}:.athenaeum/skills/scope/SKILL.md"),
        ],
    );
    let base = git(source, &["show", "main:.athenaeum/skills/scope/SKILL.md"]);
    assert_eq!(head, base);
    assert!(head.contains("scope a"), "{head}");
    // The change under review is the one commit past the base.
    let ahead = git(source, &["rev-list", "--count", &format!("main..{commit}")]);
    assert_eq!(ahead.trim(), "1");
}

#[test]
fn the_corpus_is_as_it_was_after_a_replay_of_an_athenaeum_arm_and_still_checks() {
    let scratch = Scratch::new("athenaeum-arm-corpus");
    let executor = stand_in_executor(&scratch.0.join("x"), 0.1, 1, "[]");
    let a = checkout(&scratch, "a", "scope a", "lens a\n");
    let corpus = synthetic();
    let mut before = BTreeMap::new();
    snapshot(&corpus, &mut before);

    let output = replay(
        &scratch,
        &arguments(
            &corpus,
            &scratch.0.join("out"),
            &[format!(
                "a=executor={},athenaeum={}",
                executor.display(),
                a.display()
            )],
            &["--only", "r-1", "--only", "r-2"],
        ),
    );

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let mut after = BTreeMap::new();
    snapshot(&corpus, &mut after);
    assert!(before == after, "a file of the corpus changed");
    let check = heph_in(&scratch.0, &["eval", "corpus", "check", &s(&corpus)]);
    assert_eq!(
        check.status.code(),
        Some(0),
        "{}{}",
        stdout(&check),
        stderr(&check)
    );
}

#[test]
fn the_results_record_the_checkout_and_a_hash_of_the_skills_and_packs_it_held() {
    let scratch = Scratch::new("athenaeum-arm-recorded");
    let corpus = frozen_corpus(&scratch, "c", &["Make a"]);
    let executor = stand_in_executor(&scratch.0.join("x"), 0.1, 1, "[]");
    let a = checkout(&scratch, "a", "scope a", "lens a\n");
    let same = checkout(&scratch, "same", "scope a", "lens a\n");
    let other = checkout(&scratch, "other", "scope b", "lens a\n");
    let exec = format!("executor={}", executor.display());

    let output = replay(
        &scratch,
        &arguments(
            &corpus,
            &scratch.0.join("out"),
            &[
                format!("a={exec},athenaeum={}", a.display()),
                format!("same={exec},athenaeum={}", same.display()),
                format!("plain={exec}"),
            ],
            &[],
        ),
    );
    // Three arms that differ from the first in one thing at most: a and same differ in the
    // directory only; a and plain in whether there is one.
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let arms = results(&scratch, "out")["arms"].clone();
    let arm = |name: &str| -> Value {
        arms.as_array()
            .expect("arms")
            .iter()
            .find(|a| a["name"] == name)
            .expect("an arm")
            .clone()
    };
    assert_eq!(arm("a")["athenaeum"], a.display().to_string());
    let hash = arm("a")["athenaeum_sha256"]
        .as_str()
        .expect("a hash")
        .to_owned();
    assert_eq!(hash.len(), 64);
    assert_eq!(
        arm("same")["athenaeum_sha256"],
        hash,
        "the same files are the same hash wherever they are"
    );
    assert!(arm("plain")["athenaeum"].is_null() && arm("plain")["athenaeum_sha256"].is_null());

    let two = replay(
        &scratch,
        &arguments(
            &corpus,
            &scratch.0.join("out2"),
            &[
                format!("a={exec},athenaeum={}", a.display()),
                format!("other={exec},athenaeum={}", other.display()),
            ],
            &[],
        ),
    );
    assert_eq!(two.status.code(), Some(0), "{}", stderr(&two));
    let other_hash = results(&scratch, "out2")["arms"][1]["athenaeum_sha256"]
        .as_str()
        .expect("a hash")
        .to_owned();
    assert_ne!(other_hash, hash, "another skill is another hash");
}

#[test]
fn a_report_says_what_each_arm_was_when_an_arm_is_a_checkout() {
    let scratch = Scratch::new("athenaeum-arm-report");
    let corpus = frozen_corpus(&scratch, "c", &["Make a"]);
    let executor = stand_in_executor(&scratch.0.join("x"), 0.1, 1, "[]");
    let a = checkout(&scratch, "a", "scope a", "lens a\n");
    let b = checkout(&scratch, "b", "scope b", "lens a\n");
    let exec = format!("executor={}", executor.display());
    let out = scratch.0.join("out");
    let output = replay(
        &scratch,
        &arguments(
            &corpus,
            &out,
            &[
                format!("candidate={exec},athenaeum={}", a.display()),
                format!("current={exec},athenaeum={}", b.display()),
            ],
            &[],
        ),
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let json = scratch.0.join("report.json");

    let report = heph_in(
        &scratch.0,
        &[
            "eval",
            "report",
            "--results",
            &s(&out.join("results.json")),
            "--baseline",
            "current",
            "--json",
            &s(&json),
        ],
    );

    assert_eq!(report.status.code(), Some(0), "{}", stderr(&report));
    let text = stdout(&report);
    assert!(
        text.contains("athenaeum") && text.contains(&b.display().to_string()),
        "the printed report names the checkouts: {text}"
    );
    let value: Value = serde_json::from_str(&scratch.read("report.json")).expect("report JSON");
    let arms = value["arms"].as_array().expect("the report's arms");
    assert!(
        arms.iter().all(|a| a["athenaeum_sha256"].is_string()),
        "{value}"
    );

    // The gate's report, which a release rests on, says the same.
    let gate_report = scratch.0.join("gate-report.json");
    let thresholds = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../evals/thresholds.toml");
    let gate = heph_in(
        &scratch.0,
        &[
            "eval",
            "gate",
            "--results",
            &s(&out.join("results.json")),
            "--candidate",
            "candidate",
            "--current",
            "current",
            "--thresholds",
            &s(&thresholds),
            "--candidate-commit",
            &"a".repeat(40),
            "--report-out",
            &s(&gate_report),
        ],
    );
    // One entry is too few to pass; the report is written all the same.
    assert_eq!(
        gate.status.code(),
        Some(1),
        "{}{}",
        stdout(&gate),
        stderr(&gate)
    );
    let written: Value = serde_json::from_str(&scratch.read("gate-report.json")).expect("report");
    let gate_arms = written["arms"].as_array().expect("the gate report's arms");
    assert_eq!(gate_arms.len(), 2);
    assert!(
        gate_arms.iter().all(|a| a["athenaeum_sha256"]
            .as_str()
            .is_some_and(|h| h.len() == 64)),
        "{written}"
    );
}

#[test]
fn an_arm_with_a_checkout_and_a_skill_is_refused_since_that_is_two_ways_to_say_the_skills() {
    let scratch = Scratch::new("athenaeum-arm-and-skill");
    let corpus = frozen_corpus(&scratch, "c", &["Make a"]);
    let executor = stand_in_executor(&scratch.0.join("x"), 0.1, 1, "[]");
    let a = checkout(&scratch, "a", "scope a", "lens a\n");
    scratch.write("skill.md", "# s\n");

    let output = replay(
        &scratch,
        &arguments(
            &corpus,
            &scratch.0.join("out"),
            &[format!(
                "a=executor={},athenaeum={},skill=scope={}",
                executor.display(),
                a.display(),
                scratch.0.join("skill.md").display()
            )],
            &[],
        ),
    );

    assert_ne!(output.status.code(), Some(0));
    assert!(
        stderr(&output).contains("an arm has one and not both"),
        "{}",
        stderr(&output)
    );
    assert_eq!(starts(&scratch.0.join("x")), 0);
}

#[test]
fn arms_that_differ_in_the_checkout_and_in_the_model_differ_in_two_things_and_are_refused() {
    let scratch = Scratch::new("athenaeum-arm-two-things");
    let corpus = frozen_corpus(&scratch, "c", &["Make a"]);
    let executor = stand_in_executor(&scratch.0.join("x"), 0.1, 1, "[]");
    let a = checkout(&scratch, "a", "scope a", "lens a\n");
    let b = checkout(&scratch, "b", "scope b", "lens a\n");
    let exec = format!("executor={}", executor.display());

    let output = replay(
        &scratch,
        &arguments(
            &corpus,
            &scratch.0.join("out"),
            &[
                format!("a={exec},athenaeum={}", a.display()),
                format!("b={exec},athenaeum={},model=opus", b.display()),
            ],
            &[],
        ),
    );

    assert_eq!(output.status.code(), Some(2), "{}", stdout(&output));
    assert!(
        stderr(&output).contains("differ in one thing"),
        "{}",
        stderr(&output)
    );
    assert_eq!(starts(&scratch.0.join("x")), 0);
}

#[test]
fn a_checkout_with_no_pack_for_a_lens_the_corpus_asks_for_is_refused_before_anything_runs() {
    let scratch = Scratch::new("athenaeum-arm-missing-lens");
    let executor = stand_in_executor(&scratch.0.join("x"), 0.1, 1, "[]");
    scratch.write("nolens/skills/scope/SKILL.md", "# Scope\n");
    scratch.write("nolens/packs/rust/review.md", "a lens for another stack\n");

    let output = replay(
        &scratch,
        &arguments(
            &synthetic(),
            &scratch.0.join("out"),
            &[format!(
                "candidate=executor={},athenaeum={}",
                executor.display(),
                scratch.0.join("nolens").display()
            )],
            &["--only", "r-1"],
        ),
    );

    assert_ne!(output.status.code(), Some(0));
    let said = stderr(&output);
    assert!(
        said.contains("candidate") && said.contains("python"),
        "names the arm and the lens: {said}"
    );
    assert_eq!(starts(&scratch.0.join("x")), 0, "nothing was run");
}

#[test]
fn a_directory_that_is_not_a_checkout_is_refused_before_anything_runs() {
    let scratch = Scratch::new("athenaeum-arm-not-a-checkout");
    let corpus = frozen_corpus(&scratch, "c", &["Make a"]);
    let executor = stand_in_executor(&scratch.0.join("x"), 0.1, 1, "[]");
    scratch.write("empty/README.md", "no skills here\n");

    for directory in ["empty", "missing"] {
        let output = replay(
            &scratch,
            &arguments(
                &corpus,
                &scratch.0.join("out"),
                &[format!(
                    "a=executor={},athenaeum={}",
                    executor.display(),
                    scratch.0.join(directory).display()
                )],
                &[],
            ),
        );
        assert_ne!(output.status.code(), Some(0), "{directory}");
        assert!(
            stderr(&output).contains("is not an Athenaeum checkout"),
            "{directory}: {}",
            stderr(&output)
        );
    }
    assert_eq!(starts(&scratch.0.join("x")), 0);
}
