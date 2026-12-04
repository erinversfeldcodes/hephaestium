//! A run says which model answered it, apart from the model it was asked to use, and carries a
//! hash of the configuration it ran under.

mod common;

use common::{Scratch, kinds, manifest, run_with, source, workload};
use contracts::v1alpha1::event::Kind;
use executor::adapter::Adapter;
use executor::claude_code::ClaudeCode;
use serde_json::{Value, json};

#[test]
fn claude_codes_answer_names_the_model_that_gave_it() {
    let line = json!({"type": "assistant", "message": {
        "model": "claude-x-9-20270101", "content": [{"type": "text", "text": "Done."}]
    }});

    let events = ClaudeCode.translate(&line.to_string()).expect("a line");

    let Some(Kind::ModelAnswered(answered)) = events.first() else {
        panic!("the model is not said first: {events:?}");
    };
    assert_eq!(answered.model, "claude-x-9-20270101");
}

#[test]
fn a_message_claude_code_made_up_itself_names_no_model() {
    let line = json!({"type": "assistant", "message": {
        "model": "<synthetic>", "content": [{"type": "text", "text": "No response."}]
    }});

    let events = ClaudeCode.translate(&line.to_string()).expect("a line");

    assert!(
        !events.iter().any(|k| matches!(k, Kind::ModelAnswered(_))),
        "{events:?}"
    );
}

fn ran(name: &str, lines: &[Value]) -> common::Ran {
    let scratch = Scratch::new(name);
    let (_, commit) = source(&scratch, &manifest(&[]));
    let mut asked = workload(&commit);
    asked["runtime"]["model"] = json!("sonnet");
    let text = lines
        .iter()
        .map(Value::to_string)
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    let ran = run_with(scratch, &asked, Some(&text), &[]);
    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    ran
}

fn answered(model: &str) -> Value {
    json!({"modelAnswered": {"model": model}})
}

fn skill(sha: char) -> Value {
    let sha: String = std::iter::repeat_n(sha, 64).collect();
    json!({"skillLoaded": {"name": "scope-request", "path": "skills/scope-request/SKILL.md", "sha256": sha}})
}

#[test]
fn the_record_keeps_the_model_that_answered_apart_from_the_alias_asked_for() {
    let said = json!({"agentMessage": {"text": "Done."}});
    let ran = ran(
        "model-answered",
        &[
            answered("claude-x-9"),
            said.clone(),
            answered("claude-x-9"),
            answered("claude-y-1"),
            said,
        ],
    );

    let record = ran.record();
    assert_eq!(record.models_answered, ["claude-x-9", "claude-y-1"]);
    let asked = record.workload.as_ref().and_then(|w| w.runtime.as_ref());
    assert_eq!(asked.expect("a runtime").model, "sonnet");
    // Said once for each change of model, not once for each message.
    let said = kinds(&ran.events())
        .into_iter()
        .filter(|k| *k == "model_answered")
        .count();
    assert_eq!(said, 2);
}

#[test]
fn a_run_whose_runtime_names_no_model_records_none() {
    let ran = ran(
        "model-unsaid",
        &[json!({"agentMessage": {"text": "Done."}})],
    );

    assert_eq!(ran.record().models_answered, Vec::<String>::new());
}

#[test]
fn two_runs_under_one_configuration_share_a_hash_and_a_changed_skill_changes_it() {
    let hash = |name: &str, lines: &[Value]| ran(name, lines).record().configuration_sha256;

    let first = hash("hash-first", &[skill('a'), answered("claude-x-9")]);
    let again = hash("hash-again", &[skill('a'), answered("claude-y-1")]);
    let changed = hash("hash-changed", &[skill('b'), answered("claude-x-9")]);

    assert_eq!(first.len(), 64, "{first}");
    assert_eq!(first, again, "what answered is not part of what was set up");
    assert_ne!(first, changed);
}
