//! A run that has a stack in its manifest starts it after the other gates have passed, as a gate
//! called `stack` (#496). The manifest key needs an Athenaeum release that has it: against one
//! that does not, these tests say so and stop, and they run as soon as the pin moves to one that
//! does.

mod common;

use std::fmt::Write as _;

use common::{IDENTITY, agent_script, manifest, rig, run};
use contracts::v1alpha1::finished::Outcome;
use serde_json::Value;

fn with_stack(journey: &str) -> String {
    let mut text = manifest(&[]);
    write!(
        text,
        "\n[stack]\nstart = [\"sh\", \"-c\", \"touch up\"]\nready = [\"sh\", \"-c\", \"test -f up\"]\nready_timeout_seconds = 5\nstop = [\"sh\", \"-c\", \"rm -f up\"]\ntimeout_seconds = 10\n\n[stack.journey]\nrun = [\"sh\", \"-c\", {journey:?}]\ntimeout_seconds = 10\nevidence = [\"evidence/**\"]\n"
    )
    .expect("a string");
    text
}

fn pinned_release_knows_the_stack(text: &str) -> bool {
    let known = heph::manifest::check(text).is_ok();
    if !known {
        eprintln!("skipped: the pinned Athenaeum release has no [stack] in its manifest schema");
    }
    known
}

fn gate_finished(events: &[contracts::v1alpha1::Event], name: &str) -> Option<Value> {
    events
        .iter()
        .map(|event| serde_json::to_value(event).expect("JSON"))
        .find(|event| event["gateFinished"]["name"] == name)
        .map(|event| event["gateFinished"].clone())
}

/// The agent leaves the stack's own files out of its change.
fn leaving_the_stack_out() -> String {
    agent_script("printf 'evidence/\\nup\\n' > .gitignore;")
}

#[test]
fn a_stack_is_a_gate_of_the_run_with_its_evidence_in_the_result() {
    let text = with_stack("mkdir -p evidence; echo seen > evidence/trace.txt");
    if !pinned_release_knows_the_stack(&text) {
        return;
    }

    let (ran, _, _) = run(
        rig("stack-run", &text),
        &leaving_the_stack_out(),
        true,
        0,
        &IDENTITY,
    );

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    let events = ran.events();
    assert_eq!(common::finished(&events).0, Outcome::Completed);
    let finished = gate_finished(&events, "stack").expect("the stack gate finished");
    assert_eq!(finished["result"]["outcome"], "passed", "{finished}");
    assert_eq!(finished["result"]["report"]["journey"], "passed");
    assert_eq!(
        finished["result"]["report"]["evidence"][0]["path"],
        "evidence/trace.txt"
    );
}

#[test]
fn a_journey_that_fails_fails_the_run_before_anything_is_pushed() {
    let text = with_stack("exit 1");
    if !pinned_release_knows_the_stack(&text) {
        return;
    }

    let (ran, _, _) = run(
        rig("stack-run-fails", &text),
        &leaving_the_stack_out(),
        true,
        0,
        &IDENTITY,
    );

    let events = ran.events();
    assert_eq!(
        common::finished(&events).0,
        Outcome::Failed,
        "{}",
        ran.stderr()
    );
    assert!(
        common::finished(&events).1.contains("stack"),
        "{}",
        common::finished(&events).1
    );
    let finished = gate_finished(&events, "stack").expect("the stack gate finished");
    assert_eq!(finished["result"]["outcome"], "failed");
    assert_eq!(
        finished["result"]["report"]["stopped"], true,
        "it was stopped all the same"
    );
    assert!(ran.record().pull_request.is_none());
}
