//! `heph eval replay`: running each entry of a frozen corpus through each arm, repeated, inside a
//! budget, and keeping what each run cost and how it ended.
//!
//! The executors here are stand-ins that write a run record, so this proves what the replay does
//! with an arm, a repeat, a budget and a record. It does not prove what a real agent does: no
//! paid replay was run.

mod common;

use common::eval::{frozen_corpus, stand_in_executor, starts};
use common::{Scratch, heph_in, stderr, stdout};
use serde_json::Value;

fn replay(scratch: &Scratch, args: &[&str]) -> std::process::Output {
    let mut all = vec!["eval", "replay"];
    all.extend_from_slice(args);
    heph_in(&scratch.0, &all)
}

fn results(scratch: &Scratch, out: &str) -> Value {
    serde_json::from_str(&scratch.read(&format!("{out}/results.json"))).expect("results JSON")
}

fn s(path: &std::path::Path) -> String {
    path.to_string_lossy().into_owned()
}

#[test]
fn every_entry_runs_through_every_arm_for_each_repeat_in_a_scratch_directory() {
    let scratch = Scratch::new("eval-replay");
    let corpus = frozen_corpus(&scratch, "c", &["Make a", "Make b"]);
    let new = stand_in_executor(&scratch.0.join("new"), 0.20, 5, "[]");
    let old = stand_in_executor(&scratch.0.join("old"), 0.40, 8, "[]");
    let out = scratch.0.join("out");

    let output = replay(
        &scratch,
        &[
            "--corpus",
            &s(&corpus),
            "--arm",
            &format!("candidate=executor={}", new.display()),
            "--arm",
            &format!("current=executor={}", old.display()),
            "--repeat",
            "2",
            "--budget-usd",
            "50",
            "--out",
            &s(&out),
        ],
    );

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(starts(&scratch.0.join("new")), 4);
    assert_eq!(starts(&scratch.0.join("old")), 4);
    let results = results(&scratch, "out");
    let runs = results["runs"].as_array().expect("runs");
    assert_eq!(runs.len(), 8);
    assert_eq!(results["planned_runs"], 8);
    assert_eq!(results["stopped_by_budget"], false);
    assert_eq!(results["corpus"], "tiny");
    assert_eq!(results["frozen_on"], "2026-12-04");
    let candidate: Vec<&Value> = runs.iter().filter(|r| r["arm"] == "candidate").collect();
    assert_eq!(candidate.len(), 4);
    assert!(
        candidate
            .iter()
            .all(|r| r["outcome"] == "completed" && r["delivered"] == true)
    );
    assert!(
        candidate
            .iter()
            .all(|r| (r["cost_usd"].as_f64().unwrap() - 0.20).abs() < 1e-9)
    );
    assert!(
        candidate.iter().all(|r| r["duration_ms"] == 5000),
        "{candidate:?}"
    );
    assert!(
        runs.iter()
            .filter(|r| r["arm"] == "current")
            .all(|r| r["duration_ms"] == 8000)
    );
    let spent = results["spent_usd"].as_f64().unwrap();
    assert!((spent - 2.4).abs() < 1e-9, "{spent}");

    // What the executor was told: a workload for the entry at the commit of its files, a local
    // source, and no delivery; nothing is written outside the scratch directory.
    let calls = std::fs::read_to_string(scratch.0.join("new/calls.log")).unwrap();
    assert!(!calls.contains("--deliver"), "{calls}");
    assert!(calls.contains("--source"), "{calls}");
    let workload: Value = serde_json::from_str(
        &std::fs::read_to_string(scratch.0.join("new/workload-1.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(workload["repository"]["name"], "widgets");
    assert_eq!(
        workload["repository"]["baseCommit"].as_str().unwrap().len(),
        40
    );
    assert!(
        workload["ticket"]["body"]
            .as_str()
            .unwrap()
            .contains("what to do")
    );
    assert!(out.join("runs").is_dir());
}

#[test]
fn a_corpus_changed_since_it_was_frozen_is_not_replayed() {
    let scratch = Scratch::new("eval-replay-frozen");
    let corpus = frozen_corpus(&scratch, "c", &["Make a"]);
    let executor = stand_in_executor(&scratch.0.join("x"), 0.1, 1, "[]");
    scratch.write("c/fixtures/e0/README.md", "edited after the freeze\n");

    let output = replay(
        &scratch,
        &[
            "--corpus",
            &s(&corpus),
            "--arm",
            &format!("a=executor={}", executor.display()),
            "--budget-usd",
            "5",
            "--out",
            &s(&scratch.0.join("out")),
        ],
    );

    assert_eq!(output.status.code(), Some(1), "{}", stdout(&output));
    assert!(
        stderr(&output).contains("entry e0 changed since it was frozen"),
        "{}",
        stderr(&output)
    );
    assert_eq!(starts(&scratch.0.join("x")), 0, "nothing ran");
}

#[test]
fn the_suite_stops_before_a_run_that_could_take_it_past_its_budget_and_says_so() {
    let scratch = Scratch::new("eval-replay-budget");
    let corpus = frozen_corpus(&scratch, "c", &["Make a", "Make b"]);
    let executor = stand_in_executor(&scratch.0.join("x"), 0.20, 1, "[]");

    let output = replay(
        &scratch,
        &[
            "--corpus",
            &s(&corpus),
            "--arm",
            &format!("a=executor={}", executor.display()),
            "--arm",
            &format!("b=executor={}", executor.display()),
            "--repeat",
            "2",
            "--budget-usd",
            "0.5",
            "--run-budget-usd",
            "0.3",
            "--out",
            &s(&scratch.0.join("out")),
        ],
    );

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    // Two runs cost 0.40; a third could cost 0.30 more, which is over 0.50.
    assert_eq!(starts(&scratch.0.join("x")), 2);
    let results = results(&scratch, "out");
    assert_eq!(results["stopped_by_budget"], true);
    assert_eq!(results["planned_runs"], 8);
    assert_eq!(results["completed_runs"], 2);
    assert!((results["spent_usd"].as_f64().unwrap() - 0.4).abs() < 1e-9);
    let said = stdout(&output);
    assert!(
        said.contains("stopped: the next run could take the suite past its budget of $0.50"),
        "{said}"
    );
    assert!(
        said.contains("spent $0.400 of $0.50; 2 of 8 runs done"),
        "{said}"
    );
}

#[test]
fn a_run_with_no_cost_in_its_record_is_charged_its_whole_cap_and_a_crashed_executor_is_a_failure_not_a_stop()
 {
    let scratch = Scratch::new("eval-replay-crash");
    let corpus = frozen_corpus(&scratch, "c", &["Make a", "explode now"]);
    let executor = stand_in_executor(&scratch.0.join("x"), 0.20, 1, "[]");

    let output = replay(
        &scratch,
        &[
            "--corpus",
            &s(&corpus),
            "--arm",
            &format!("a=executor={}", executor.display()),
            "--budget-usd",
            "10",
            "--out",
            &s(&scratch.0.join("out")),
        ],
    );

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let results = results(&scratch, "out");
    let runs = results["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 2);
    let crashed = runs.iter().find(|r| r["entry"] == "e1").unwrap();
    assert_eq!(crashed["outcome"], "executor_error");
    assert_eq!(crashed["delivered"], false);
    assert!(
        crashed["cost_usd"].is_null(),
        "an unknown cost is not guessed"
    );
    assert!(crashed["reason"].as_str().unwrap().contains("boom"));
    // 0.20 known, and the unknown one charged the default cap of 1.00.
    assert!(
        (results["spent_usd"].as_f64().unwrap() - 1.2).abs() < 1e-9,
        "{}",
        results["spent_usd"]
    );
}

#[test]
fn an_executor_that_never_ends_is_stopped_after_the_run_timeout_and_its_grace_and_the_suite_goes_on()
 {
    let scratch = Scratch::new("eval-replay-hang");
    let corpus = frozen_corpus(&scratch, "c", &["Make a", "stand-in-hangs"]);
    let executor = stand_in_executor(&scratch.0.join("x"), 0.20, 1, "[]");
    let began = std::time::Instant::now();

    let output = replay(
        &scratch,
        &[
            "--corpus",
            &s(&corpus),
            "--arm",
            &format!("a=executor={}", executor.display()),
            "--budget-usd",
            "10",
            "--timeout-seconds",
            "1",
            "--grace-seconds",
            "1",
            "--out",
            &s(&scratch.0.join("out")),
        ],
    );

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert!(began.elapsed() < std::time::Duration::from_secs(120));
    let results = results(&scratch, "out");
    let runs = results["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 2, "the run after the hung one was made");
    let hung = runs.iter().find(|r| r["entry"] == "e1").unwrap();
    assert_eq!(hung["outcome"], "executor_error");
    assert!(
        hung["reason"]
            .as_str()
            .unwrap()
            .contains("did not end within"),
        "{hung}"
    );
}

#[test]
fn each_row_carries_the_context_use_its_record_gave_and_none_when_the_record_gave_none() {
    let scratch = Scratch::new("eval-replay-context");
    let corpus = frozen_corpus(&scratch, "c", &["Make a", "stand-in-context"]);
    let executor = stand_in_executor(&scratch.0.join("x"), 0.20, 1, "[]");

    let output = replay(
        &scratch,
        &[
            "--corpus",
            &s(&corpus),
            "--arm",
            &format!("a=executor={}", executor.display()),
            "--budget-usd",
            "10",
            "--out",
            &s(&scratch.0.join("out")),
        ],
    );

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let results = results(&scratch, "out");
    let runs = results["runs"].as_array().unwrap();
    let with = runs.iter().find(|r| r["entry"] == "e1").unwrap();
    assert_eq!(with["context_use"]["peak_input_tokens"], 148_000, "{with}");
    assert_eq!(with["context_use"]["requests"], 3);
    assert_eq!(with["context_use"]["compactions"], 1);
    assert!(
        with["context_use"].get("cache_read_share").is_none(),
        "a figure the record left out stays absent: {with}"
    );
    let without = runs.iter().find(|r| r["entry"] == "e0").unwrap();
    assert!(without.get("context_use").is_none(), "{without}");
}

#[test]
fn an_arm_may_vary_the_model_or_one_skill_and_the_executor_is_given_that_and_only_that() {
    let scratch = Scratch::new("eval-replay-arms");
    let corpus = frozen_corpus(&scratch, "c", &["Make a"]);
    let executor = stand_in_executor(&scratch.0.join("x"), 0.1, 1, "[]");
    scratch.write("skills/new-scope.md", "# The new scope skill\n");
    let run = |arms: &[String], out: &str| {
        let mut args = vec![
            "--corpus".to_owned(),
            s(&corpus),
            "--budget-usd".to_owned(),
            "5".to_owned(),
            "--out".to_owned(),
            s(&scratch.0.join(out)),
        ];
        for arm in arms {
            args.push("--arm".to_owned());
            args.push(arm.clone());
        }
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        replay(&scratch, &refs)
    };
    let exec = format!("executor={}", executor.display());

    let by_model = run(
        &[
            format!("a={exec},model=sonnet"),
            format!("b={exec},model=opus"),
        ],
        "by-model",
    );
    assert_eq!(by_model.status.code(), Some(0), "{}", stderr(&by_model));
    let models: Vec<String> = (1..=2)
        .map(|n| {
            let w: Value = serde_json::from_str(
                &std::fs::read_to_string(scratch.0.join(format!("x/workload-{n}.json"))).unwrap(),
            )
            .unwrap();
            w["runtime"]["model"].as_str().unwrap().to_owned()
        })
        .collect();
    assert!(
        models.contains(&"sonnet".to_owned()) && models.contains(&"opus".to_owned()),
        "{models:?}"
    );

    let skill = format!(
        "{exec},skill=scope={}",
        scratch.0.join("skills/new-scope.md").display()
    );
    let by_skill = run(&[format!("a={exec}"), format!("b={skill}")], "by-skill");
    assert_eq!(by_skill.status.code(), Some(0), "{}", stderr(&by_skill));
    let seen: Vec<String> = (3..=4)
        .map(|n| {
            std::fs::read_to_string(scratch.0.join(format!("x/skill-{n}.txt"))).unwrap_or_default()
        })
        .collect();
    assert!(
        seen.iter().any(|t| t.contains("The new scope skill")),
        "{seen:?}"
    );
    assert!(
        seen.iter().any(String::is_empty),
        "the other arm has the skill the repository had: {seen:?}"
    );

    let two = run(
        &[
            format!("a={exec}"),
            format!(
                "b={exec},model=opus,skill=scope={}",
                scratch.0.join("skills/new-scope.md").display()
            ),
        ],
        "two",
    );
    assert_eq!(two.status.code(), Some(2), "{}", stdout(&two));
    assert!(
        stderr(&two).contains("differ in one thing"),
        "{}",
        stderr(&two)
    );
}

#[test]
fn a_review_entry_runs_one_lens_and_its_findings_are_kept() {
    let scratch = Scratch::new("eval-replay-review");
    scratch.write(
        "c/corpus.toml",
        "schema_version = 0\nname = \"lens\"\n\n[[entry]]\nid = \"r0\"\nkind = \"review\"\ntitle = \"Review the parser\"\nbody = \"Look for defects.\"\nrepository = \"acme/widgets\"\nbase_files = \"fixtures/r0\"\nlens = \"rust\"\nlens_document = \"lens/rust.md\"\n\n[[entry.planted]]\nfile = \"src/lib.rs\"\nline = 3\n",
    );
    scratch.write("c/fixtures/r0/src/lib.rs", "a\nb\nc\n");
    scratch.write("c/lens/rust.md", "Look at ownership.\n");
    common::eval::freeze(&scratch, &scratch.0.join("c"));
    let findings =
        r#"[{"severity":"P1","blocking":true,"title":"Unwrap","evidence":"src/lib.rs:3 unwraps"}]"#;
    let executor = stand_in_executor(&scratch.0.join("x"), 0.1, 1, findings);

    let output = replay(
        &scratch,
        &[
            "--corpus",
            &s(&scratch.0.join("c")),
            "--arm",
            &format!("a=executor={}", executor.display()),
            "--budget-usd",
            "5",
            "--out",
            &s(&scratch.0.join("out")),
        ],
    );

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let workload: Value = serde_json::from_str(
        &std::fs::read_to_string(scratch.0.join("x/workload-1.json")).unwrap(),
    )
    .unwrap();
    // The executor reads the pull request's description through `gh`; a replay gives it one that
    // answers that read with the entry's text.
    let calls = std::fs::read_to_string(scratch.0.join("x/calls.log")).unwrap();
    let gh = calls
        .split("--gh ")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .expect("a --gh");
    let described = std::process::Command::new(gh)
        .args(["pr", "view", "u", "--json", "body", "--jq", ".body"])
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&described.stdout),
        "Look for defects."
    );
    assert!(
        !std::process::Command::new(gh)
            .args(["pr", "merge"])
            .status()
            .unwrap()
            .success()
    );
    assert_eq!(workload["review"]["lens"], "rust");
    assert!(
        workload["review"]["lensDocument"]
            .as_str()
            .unwrap()
            .contains("ownership")
    );
    let run = &results(&scratch, "out")["runs"][0];
    assert_eq!(run["findings"][0]["evidence"], "src/lib.rs:3 unwraps");
    assert_eq!(run["findings"][0]["blocking"], true);
}
