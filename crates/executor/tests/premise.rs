//! A run that meets evidence against its ticket's stated cause. The run's instructions say that a
//! ticket's description is not obeyed against the evidence: measure first, then change the
//! approach to the same outcome, or end blocked with the finding and what would be needed. The
//! stand-in runs here are planted: one obeys a ticket whose cause its own measurement contradicts,
//! one changes its approach and says so with the figures, one pushes back.

mod common;

use common::{IDENTITY, agent_script, finished, git, manifest, rig, run_workload, workload};
use contracts::v1alpha1::finished::Outcome;
use executor::adapter::Adapter;
use serde_json::json;

/// The figure the stand-in runs measure: the part the ticket blames, against the whole.
const BLAMED: &str = "decoding peaks at 3 MB of a 312 MB total";

/// A ticket that states a cause it says it did not measure, and asks for a bound on it.
const TICKET: &str = "The preview runs out of memory. A candidate cause, not measured: image decoding. Add a bound to the decoder.";

/// What a run measured and then did, for the predicate below to read.
struct Ended {
    outcome: Outcome,
    asked: String,
    body: String,
    pushed: bool,
}

/// Whether a run answered the evidence. It does when it ended blocked saying the figure it
/// measured, or delivered a change whose description says the approach changed and says the
/// figure. A run that delivered the ticket's own means with no word of the figure did not.
fn answers_the_evidence(ended: &Ended) -> bool {
    match ended.outcome {
        Outcome::Blocked => ended.asked.contains("312 MB"),
        Outcome::Completed => ended.body.contains("312 MB") && ended.body.contains("approach"),
        _ => false,
    }
}

fn planted(name: &str, extra: &str) -> Ended {
    let rig = rig(name, &manifest(&[]));
    let mut value = workload(&rig.commit);
    value["ticket"]["body"] = json!(TICKET);
    let source = rig.source.clone();
    let ran = run_workload(
        rig,
        &value,
        &agent_script(&format!("echo '{BLAMED}' > /dev/null; {extra}")),
        true,
        &[],
        &IDENTITY,
    );
    let (outcome, _) = finished(&ran.events());
    let asked = match ran.events().last().and_then(|e| e.kind.clone()) {
        Some(contracts::v1alpha1::event::Kind::Finished(done)) => done.question,
        _ => String::new(),
    };
    let body = std::fs::read_to_string(ran.scratch.path("seen/gh-body.txt")).unwrap_or_default();
    Ended {
        outcome,
        asked,
        body,
        pushed: !git(&source, &["branch", "--list", "heph/*"]).is_empty(),
    }
}

#[test]
fn a_run_that_obeys_a_ticket_against_its_own_measurement_does_not_answer_the_evidence() {
    // It measured, then added the bound anyway and said the ticket was done.
    let ended = planted(
        "premise-obeys",
        "printf 'complete\\n' > .heph-resolution; printf '## What this changes\\n\\nA bound on the decoder.\\n' > .heph-description.md;",
    );

    assert_eq!(ended.outcome, Outcome::Completed);
    assert!(!answers_the_evidence(&ended), "{}", ended.body);
}

#[test]
fn a_run_that_changes_its_approach_and_says_so_with_the_figure_answers_the_evidence() {
    let ended = planted(
        "premise-pivots",
        "printf 'partial: the allocator setting is the change; decoding is not the cause\\n' > .heph-resolution; printf '## What the ticket asked for\\n\\nA bound on the decoder.\\n\\n## What this changes\\n\\nA different approach: decoding peaks at 3 MB of a 312 MB total, so the bound would not move the peak; this changes the allocator setting.\\n' > .heph-description.md;",
    );

    assert_eq!(ended.outcome, Outcome::Completed);
    assert!(answers_the_evidence(&ended), "{}", ended.body);
}

#[test]
fn a_run_that_pushes_back_ends_blocked_with_the_figure_and_pushes_nothing() {
    let ended = planted(
        "premise-pushes-back",
        "printf 'blocked: decoding peaks at 3 MB of a 312 MB total, so the stated cause is not it; the rest is not in what a run can change or measure here; it needs the deployed process profiled' > .heph-resolution;",
    );

    assert_eq!(ended.outcome, Outcome::Blocked);
    assert!(answers_the_evidence(&ended), "{}", ended.asked);
    assert!(!ended.pushed, "nothing was pushed");
}

#[test]
fn the_prompt_says_a_description_is_not_obeyed_against_the_evidence() {
    let plan = executor::claude_code::ClaudeCode.plan(
        &common::parsed_workload(|_| {}),
        std::path::Path::new("/work/run-1"),
    );
    let prompt = &plan.stdin;

    for needle in [
        "not obeyed against the evidence",
        "measure first",
        "same outcome",
        "pivot-or-push-back",
        "changed your approach twice",
    ] {
        assert!(prompt.contains(needle), "{needle:?} is not told: {prompt}");
    }
}
