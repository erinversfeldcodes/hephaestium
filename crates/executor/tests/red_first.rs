//! A change is proven by a test that fails without it and passes with it. The executor takes
//! the tests the agent added, runs them against the base (the change taken out, the tests kept),
//! expects them to fail, runs them on the change and expects them to pass, and reports each. A
//! test that passes on the base proves nothing and a change with no test is not proven; both
//! are said, in the record and in the pull request, and the change is still delivered.

mod common;

use std::fmt::Write as _;

use common::{IDENTITY, agent_script, git, manifest, rig, run};
use contracts::v1alpha1::test_proof::Verdict;
use serde_json::json;

/// A component that runs the tests it is given: each is a shell script, and the file's own exit
/// is the test's answer. The base holds a value the tests ask to be changed.
fn with_tests(name: &str) -> common::Rig {
    let text = manifest(&[]).replace(
        "paths = [\"**\"]\n",
        "paths = [\"web/**\"]\ntest_changed = [\"sh\", \"-c\", \"for f in \\\"$@\\\"; do sh \\\"$f\\\" || exit 1; done\", \"sh\"]\n",
    );
    // The README belongs to a component with no tests to run.
    let text = text + "\n[components.docs]\nroot = \".\"\npaths = [\"README.md\"]\n";
    let mut rig = rig(name, &text);
    std::fs::write(rig.source.join("web/value.txt"), "broken").expect("a value");
    git(&rig.source, &["add", "."]);
    git(&rig.source, &["commit", "-q", "-m", "a value"]);
    rig.commit = git(&rig.source, &["rev-parse", "HEAD"]);
    rig
}

fn ran(name: &str, change: &str) -> common::Ran {
    let (ran, _, _) = run(with_tests(name), &agent_script(change), true, 0, &IDENTITY);
    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    ran
}

fn body(ran: &common::Ran) -> String {
    std::fs::read_to_string(ran.scratch.path("seen/gh-body.txt")).unwrap_or_default()
}

const FIX: &str = "printf fixed > web/value.txt;";
const TEST_OF_THE_FIX: &str =
    "mkdir -p web/tests; printf 'grep -q fixed web/value.txt' > web/tests/check.sh;";
const TEST_THAT_ALWAYS_PASSES: &str = "mkdir -p web/tests; printf 'true' > web/tests/check.sh;";

#[test]
fn a_test_that_fails_without_the_change_and_passes_with_it_proves_it() {
    let ran = ran("red-proven", &format!("{FIX} {TEST_OF_THE_FIX}"));

    let record = ran.record();
    let [proof] = record.proofs.as_slice() else {
        panic!("one test was added: {:?}", record.proofs);
    };
    assert_eq!(proof.path, "web/tests/check.sh");
    assert_eq!(proof.base, "failed");
    assert_eq!(proof.change, "passed");
    assert_eq!(proof.verdict, Verdict::Proven as i32);
    assert_eq!(proof.sha256.len(), 64);
    assert!(!record.untested);
    assert!(
        body(&ran).contains(
            "- `web/tests/check.sh`: proven: it fails without the change and passes with it (without the change failed, with it passed)."
        ),
        "{}",
        body(&ran)
    );
    assert!(!body(&ran).contains("NOT PROVEN"), "{}", body(&ran));
}

#[test]
fn a_test_that_passes_on_the_base_is_flagged_and_the_change_is_still_delivered() {
    let ran = ran("red-passes", &format!("{FIX} {TEST_THAT_ALWAYS_PASSES}"));

    let record = ran.record();
    assert_eq!(record.proofs[0].base, "passed");
    assert_eq!(record.proofs[0].verdict, Verdict::PassesOnBase as i32);
    let text = body(&ran);
    assert!(text.contains("passes without the change"), "{text}");
    assert!(text.contains("web/tests/check.sh"), "{text}");
    assert!(common::gh_was_called(&ran), "it is delivered, and flagged");
}

#[test]
fn a_test_that_fails_on_the_change_is_flagged_as_that() {
    let ran = ran(
        "red-fails",
        &format!("{FIX} mkdir -p web/tests; printf 'false' > web/tests/check.sh;"),
    );

    // The gates are the manifest's own; this component's test is not one, so the run goes on.
    let record = ran.record();
    assert_eq!(record.proofs[0].change, "failed");
    assert_eq!(record.proofs[0].verdict, Verdict::FailsOnChange as i32);
}

#[test]
fn a_change_to_code_with_no_test_added_is_flagged() {
    let ran = ran("red-none", FIX);

    let record = ran.record();
    assert_eq!(record.proofs, Vec::new());
    assert!(record.untested);
    assert!(body(&ran).contains("no test"), "{}", body(&ran));
}

#[test]
fn a_change_that_touches_no_code_with_tests_is_not_flagged() {
    // The change is to the README alone, which no component with tests to run owns.
    // Not the usual agent script, which changes a file under `web` as well.
    let script = format!(
        "echo more >> README.md; printf '{}' > .heph-commit-message; echo '{}'",
        common::MESSAGE.replace('\n', "\\n"),
        json!({"agentMessage": {"text": "done"}})
    );
    let (ran, _, _) = run(with_tests("red-docs"), &script, true, 0, &IDENTITY);
    assert_eq!(ran.code(), 0, "{}", ran.stderr());

    let record = ran.record();
    assert!(!record.untested, "{record:?}");
}

#[test]
fn a_script_the_agent_added_is_still_executable_after_the_check() {
    let ran = ran(
        "red-mode",
        &format!(
            "{FIX} {TEST_OF_THE_FIX} printf '#!/bin/sh\\n' > web/run.sh; chmod +x web/run.sh;"
        ),
    );

    let tree = git(&ran.scratch.path("source"), &["branch", "--list", "heph/*"]);
    let branch = tree.trim_start_matches(['*', ' ']).to_owned();
    let listing = git(
        &ran.scratch.path("source"),
        &["ls-tree", &branch, "web/run.sh"],
    );
    assert!(
        listing.starts_with("100755"),
        "its mode was lost: {listing}"
    );
}

#[test]
fn more_test_files_than_the_bound_are_left_unproven_and_say_so() {
    let mut many = String::new();
    for n in 0..25 {
        let _ = write!(
            many,
            "printf 'grep -q fixed web/value.txt' > web/tests/check{n}.sh;"
        );
    }
    let ran = ran("red-many", &format!("{FIX} mkdir -p web/tests; {many}"));

    let record = ran.record();
    assert_eq!(record.proofs.len(), 25);
    let unrun = record
        .proofs
        .iter()
        .filter(|p| p.verdict == Verdict::CouldNotRun as i32)
        .count();
    assert_eq!(unrun, 5, "the twenty are run and the rest are not");
    assert!(body(&ran).contains("could not be run"), "{}", body(&ran));
}

#[test]
fn the_check_leaves_the_workspace_exactly_as_the_agent_left_it() {
    let ran = ran("red-restored", &format!("{FIX} {TEST_OF_THE_FIX}"));

    // What was pushed is the agent's change: the value is the fixed one, and the test is there.
    let branch = git(&ran.scratch.path("source"), &["branch", "--list", "heph/*"]);
    let branch = branch.trim_start_matches(['*', ' ']).to_owned();
    let shown = |file: &str| {
        git(
            &ran.scratch.path("source"),
            &["show", &format!("{branch}:{file}")],
        )
    };
    assert_eq!(shown("web/value.txt"), "fixed");
    assert_eq!(shown("web/tests/check.sh"), "grep -q fixed web/value.txt");
}
