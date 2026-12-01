//! A run that failed or timed out is diagnosed by one short call of the runtime, which
//! changes nothing, when the workload asks for it.

mod common;

use common::{Ran, Scratch, finished, manifest, run_with, source, workload};
use contracts::v1alpha1::event::Kind;
use contracts::v1alpha1::finished::Outcome;
use contracts::v1alpha1::step::Kind as StepKind;
use serde_json::{Value, json};

const SAID: &str = r#"{"cause":"tests-too-slow","said":"The whole suite was run and did not finish.","harness":true}"#;

/// A stand-in agent that answers a diagnosis when it is asked for one, and otherwise says it
/// worked and exits with `code`. It keeps what it was asked.
fn agent(code: i32, diagnosis: &str) -> Vec<String> {
    let answer = json!({"agentMessage": {"text": diagnosis}});
    let cost = json!({"cost": {"unit": "COST_UNIT_USD", "amount": 0.5, "source": "SOURCE_REPORTED_BY_RUNTIME"}});
    let script = format!(
        "asked=$(cat); case \"$asked\" in *'You are diagnosing'*) printf '%s' \"$asked\" > ../asked; \
         printf '%s\\n' '{answer}';; *) printf '%s\\n' '{work}'; printf '%s\\n' '{cost}'; exit {code};; esac",
        work = json!({"agentMessage": {"text": "I was running the whole suite."}}),
    );
    vec![
        "--agent-command".to_owned(),
        json!(["sh", "-c", script]).to_string(),
    ]
}

fn run(name: &str, edit: impl FnOnce(&mut Value), arguments: &[String]) -> Ran {
    let scratch = Scratch::new(name);
    let (_, commit) = source(&scratch, &manifest(&[]));
    let mut value = workload(&commit);
    edit(&mut value);
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    run_with(scratch, &value, None, &arguments)
}

fn diagnosing(value: &mut Value) {
    value["diagnose"] = json!(true);
    value["knownCauses"] = json!(["wait-loop", "lost-database"]);
}

#[test]
fn a_failed_run_says_what_stopped_it_and_keeps_the_agents_own_account() {
    let ran = run("diagnosed", diagnosing, &agent(1, SAID));

    assert_eq!(
        finished(&ran.events()).0,
        Outcome::Failed,
        "{}",
        ran.stderr()
    );
    let record = ran.record();
    let found = record.diagnosis.clone().expect("a diagnosis");
    assert_eq!(found.cause, "tests-too-slow");
    assert_eq!(found.said, "The whole suite was run and did not finish.");
    assert!(found.harness);

    // What it was asked with: why the run ended, what the agent last said, and the causes
    // already known, so that the same cause is named the same way.
    let asked = std::fs::read_to_string(ran.scratch.path("work/asked")).expect("asked");
    assert!(asked.contains("the agent exited with code 1"), "{asked}");
    assert!(asked.contains("I was running the whole suite."), "{asked}");
    assert!(asked.contains("wait-loop"), "{asked}");

    // The last thing the stream says the agent said is its own account, not the diagnosis.
    let said: Vec<String> = ran
        .events()
        .iter()
        .filter_map(|event| match &event.kind {
            Some(Kind::AgentMessage(message)) => Some(message.text.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(said, ["I was running the whole suite."]);

    // The call is a step of its own, with the implementation's cost kept apart from it.
    let kinds: Vec<i32> = record.steps.iter().map(|step| step.kind).collect();
    assert_eq!(
        kinds,
        [StepKind::Implementation as i32, StepKind::Diagnosis as i32]
    );
}

#[test]
fn a_run_that_completed_is_not_diagnosed() {
    let ran = run("not-diagnosed", diagnosing, &agent(0, SAID));

    assert_eq!(
        finished(&ran.events()).0,
        Outcome::Completed,
        "{}",
        ran.stderr()
    );
    assert!(ran.record().diagnosis.is_none());
    assert!(!ran.scratch.path("work/asked").exists());
}

#[test]
fn a_workload_that_does_not_ask_for_it_is_not_diagnosed() {
    let ran = run("unasked", |_| {}, &agent(1, SAID));

    assert!(ran.record().diagnosis.is_none());
    assert!(!ran.scratch.path("work/asked").exists());
}

#[test]
fn a_failure_before_any_agent_started_is_diagnosed_too() {
    let scratch = Scratch::new("diagnosed-bootstrap");
    let steps: [(&[&str], Option<&str>, u64); 1] = [(&["sh", "-c", "exit 3"], None, 30)];
    let (_, commit) = source(&scratch, &manifest(&steps));
    let mut value = workload(&commit);
    diagnosing(&mut value);
    let arguments = agent(0, SAID);
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();

    let ran = run_with(scratch, &value, None, &arguments);

    assert_eq!(
        finished(&ran.events()).0,
        Outcome::Failed,
        "{}",
        ran.stderr()
    );
    assert_eq!(
        ran.record().diagnosis.expect("a diagnosis").cause,
        "tests-too-slow"
    );
    let asked = std::fs::read_to_string(ran.scratch.path("work/asked")).expect("asked");
    assert!(asked.contains("bootstrap step 1"), "{asked}");
}

#[test]
fn an_answer_that_is_not_the_asked_for_form_is_kept_as_words_with_no_cause() {
    let ran = run(
        "diagnosis-words",
        diagnosing,
        &agent(1, "I think the machine was busy."),
    );

    let found = ran.record().diagnosis.expect("a diagnosis");
    assert_eq!(found.cause, "");
    assert_eq!(found.said, "I think the machine was busy.");
    assert!(!found.harness);
}

// A run the usage limit refused says nothing of the work, and there is nothing to ask with.
#[test]
fn a_run_the_usage_limit_stopped_is_not_diagnosed() {
    let refused = json!({"type": "rate_limit_event", "rate_limit_info": {"status": "rejected"}});
    let script = format!(
        "asked=$(cat); case \"$asked\" in *'You are diagnosing'*) printf '%s' \"$asked\" > ../asked;; *) printf '%s\\n' '{refused}'; exit 1;; esac"
    );
    let arguments = [
        "--agent-command".to_owned(),
        json!(["sh", "-c", script]).to_string(),
    ];

    let ran = run("diagnosis-limited", diagnosing, &arguments);

    assert_eq!(
        finished(&ran.events()).0,
        Outcome::Limited,
        "{}",
        ran.stderr()
    );
    assert!(ran.record().diagnosis.is_none());
    assert!(!ran.scratch.path("work/asked").exists());
}

// A review that fails is asked again by what asked for it.
#[test]
fn a_run_that_only_reads_is_not_diagnosed() {
    let review = |value: &mut Value| {
        diagnosing(value);
        value["review"] = json!({"pullRequestNumber": "52", "pullRequestUrl": "https://github.com/o/r/pull/52", "lens": "spec", "lensDocument": "Read it."});
    };

    let ran = run("diagnosis-review", review, &agent(1, SAID));

    assert_eq!(
        finished(&ran.events()).0,
        Outcome::Failed,
        "{}",
        ran.stderr()
    );
    assert!(ran.record().diagnosis.is_none());
    assert!(!ran.scratch.path("work/asked").exists());
}

#[test]
fn a_run_that_timed_out_is_diagnosed() {
    let answer = json!({"agentMessage": {"text": SAID}});
    let script = format!(
        "asked=$(cat); case \"$asked\" in *'You are diagnosing'*) printf '%s\\n' '{answer}';; *) sleep 30;; esac"
    );
    let arguments = [
        "--agent-command".to_owned(),
        json!(["sh", "-c", script]).to_string(),
    ];
    let short = |value: &mut Value| {
        diagnosing(value);
        value["limits"]["timeout"] = json!("2s");
    };

    let ran = run("diagnosis-timed-out", short, &arguments);

    assert_eq!(
        finished(&ran.events()).0,
        Outcome::TimedOut,
        "{}",
        ran.stderr()
    );
    assert_eq!(
        ran.record().diagnosis.expect("a diagnosis").cause,
        "tests-too-slow"
    );
}

#[test]
fn a_run_whose_diagnosing_call_fails_ends_as_it_did_with_no_diagnosis() {
    let script =
        "asked=$(cat); case \"$asked\" in *'You are diagnosing'*) exit 7;; *) exit 1;; esac";
    let arguments = [
        "--agent-command".to_owned(),
        json!(["sh", "-c", script]).to_string(),
    ];

    let ran = run("diagnosis-broken", diagnosing, &arguments);

    let (outcome, reason) = finished(&ran.events());
    assert_eq!(outcome, Outcome::Failed, "{}", ran.stderr());
    assert!(reason.contains("exited with code 1"), "{reason}");
    assert!(ran.record().diagnosis.is_none());
}
