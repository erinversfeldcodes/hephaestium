//! Every case under `cases/runtime/`, read through the generated types.
//!
//! The cases are the contract's conformance suite: a reader in any language is
//! graded by the same files. A valid case must be accepted. An invalid case must
//! be rejected, and for the reason its `.violates` sidecar states, because a
//! case rejected for some other reason proves nothing about the rule it was
//! written for.

use std::fs;
use std::path::{Path, PathBuf};

use contracts::v1alpha1::{Adapter, Event, LaunchPlan, RunRecord, Workload};

type Reader = fn(&str) -> Result<(), String>;

fn reader<T: serde::de::DeserializeOwned>() -> Reader {
    |text| {
        serde_json::from_str::<T>(text)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

/// The message each case directory is for. A directory with no entry here is a
/// failure, so a new contract cannot be added and left ungraded.
fn readers() -> Vec<(&'static str, Reader)> {
    vec![
        ("Workload", reader::<Workload>()),
        ("Event", reader::<Event>()),
        ("RunRecord", reader::<RunRecord>()),
        ("Adapter", reader::<Adapter>()),
        ("LaunchPlan", reader::<LaunchPlan>()),
    ]
}

fn cases_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../cases/runtime")
}

fn files(directory: &Path, extension: &str) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = fs::read_dir(directory)
        .unwrap_or_else(|e| panic!("{}: {e}", directory.display()))
        .map(|entry| entry.expect("an entry").path())
        .filter(|p| p.extension().is_some_and(|x| x == extension))
        .collect();
    found.sort();
    found
}

#[test]
fn every_case_directory_has_a_reader() {
    let known: Vec<&str> = readers().iter().map(|(name, _)| *name).collect();
    for directory in fs::read_dir(cases_root()).expect("cases").flatten() {
        let name = directory.file_name().to_string_lossy().into_owned();
        assert!(
            known.contains(&name.as_str()),
            "cases/runtime/{name} has no reader in this test"
        );
    }
}

#[test]
fn every_valid_case_is_accepted() {
    for (name, read) in readers() {
        let directory = cases_root().join(name).join("valid");
        for case in files(&directory, "json") {
            let text = fs::read_to_string(&case).expect("a case");
            if let Err(error) = read(&text) {
                panic!("{}: a valid case was rejected: {error}", case.display());
            }
        }
    }
}

/// How this reader words each kind of violation, matched against its error.
/// Each reader brings its own table: this one reports a position for a bad value
/// and not the value, so only an unknown field or enum name is also checked for
/// the name the case states.
fn wording(kind: &str) -> &'static [&'static str] {
    match kind {
        "unknown-field" => &["unknown field"],
        "bad-enum" => &["unknown variant", "unknown enum", "invalid value"],
        "bad-duration" => &["invalid", "duration"],
        "bad-timestamp" => &["premature end of input", "invalid", "timestamp"],
        "bad-number" => &["invalid", "out of range", "number", "integer"],
        "wrong-type" => &["invalid type", "expected"],
        "multiple-oneof" => &["multiple", "oneof", "duplicate"],
        other => panic!("a case states a kind this test has no wording for: {other}"),
    }
}

#[test]
fn every_invalid_case_is_rejected_for_the_reason_it_states() {
    let mut failures = Vec::new();
    for (name, read) in readers() {
        let directory = cases_root().join(name).join("invalid");
        for case in files(&directory, "json") {
            let sidecar = case.with_extension("violates");
            let statement = fs::read_to_string(&sidecar)
                .unwrap_or_else(|_| panic!("{} has no .violates sidecar", case.display()));
            let (kind, what) = statement
                .trim()
                .split_once(' ')
                .unwrap_or_else(|| panic!("{}: not '<kind> <what>'", sidecar.display()));
            let text = fs::read_to_string(&case).expect("a case");
            let Err(error) = read(&text) else {
                failures.push(format!(
                    "{}: was accepted, but must be rejected as {kind}",
                    case.display()
                ));
                continue;
            };
            let lower = error.to_lowercase();
            if !wording(kind).iter().any(|w| lower.contains(w)) {
                failures.push(format!(
                    "{}: rejected for the wrong reason\n  stated: {kind} {what}\n  reported: {error}",
                    case.display()
                ));
            } else if matches!(kind, "unknown-field" | "bad-enum")
                && !lower.contains(&what.to_lowercase())
            {
                failures.push(format!(
                    "{}: rejected as {kind}, but the report does not mention '{what}'\n  reported: {error}",
                    case.display()
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn time_spent_survives_a_round_trip_and_is_optional() {
    use contracts::v1alpha1::{CallTime, KindTime, RepeatedCommand, TimeSpent};

    let base = fs::read_to_string(cases_root().join("RunRecord/valid/timed-out.json")).unwrap();
    let without: RunRecord = serde_json::from_str(&base).unwrap();
    assert!(
        without.time_spent.is_none(),
        "a record without the field reads as absent"
    );

    let mut record = without;
    record.time_spent = Some(TimeSpent {
        by_kind: vec![KindTime {
            kind: "waiting".into(),
            ms: 900_000,
        }],
        longest: vec![CallTime {
            name: "Bash".into(),
            command: "sleep 600".into(),
            ms: 600_000,
        }],
        unreturned: vec![CallTime {
            name: "Bash".into(),
            command: "cargo test".into(),
            ms: 300_000,
        }],
        repeated_commands: vec![RepeatedCommand {
            command: "cargo test".into(),
            times: 3,
        }],
    });
    let text = serde_json::to_string(&record).unwrap();
    assert!(text.contains("\"timeSpent\""), "camelCase key: {text}");
    assert!(
        text.contains("\"ms\":\"900000\""),
        "uint64 as a string: {text}"
    );
    assert!(
        text.contains("\"repeatedCommands\""),
        "camelCase key: {text}"
    );
    let back: RunRecord = serde_json::from_str(&text).unwrap();
    assert_eq!(back.time_spent, record.time_spent);

    let mut empty = record;
    empty.time_spent = Some(TimeSpent::default());
    let back: RunRecord = serde_json::from_str(&serde_json::to_string(&empty).unwrap()).unwrap();
    let spent = back.time_spent.expect("an empty time_spent is kept");
    assert!(spent.by_kind.is_empty() && spent.longest.is_empty());
    assert!(spent.unreturned.is_empty() && spent.repeated_commands.is_empty());
}

#[test]
fn a_run_that_pushed_without_a_pull_request_keeps_its_branch_through_a_round_trip() {
    use contracts::v1alpha1::finished::Outcome;

    let record_case = cases_root().join("RunRecord/valid/pushed-without-a-pull-request.json");
    let record: RunRecord =
        serde_json::from_str(&fs::read_to_string(record_case).expect("a case")).expect("a record");
    assert_eq!(record.outcome(), Outcome::PushedWithoutPullRequest);
    let kept = record.pushed_branch.as_ref().expect("the branch is kept");
    assert_eq!(kept.branch, "heph/12-a-fix");

    let again: RunRecord =
        serde_json::from_str(&serde_json::to_string(&record).expect("written")).expect("read");
    assert_eq!(again, record);

    let event_case = cases_root().join("Event/valid/finished-pushed-without-pull-request.json");
    let event: Event =
        serde_json::from_str(&fs::read_to_string(event_case).expect("a case")).expect("an event");
    let again: Event =
        serde_json::from_str(&serde_json::to_string(&event).expect("written")).expect("read");
    assert_eq!(again, event);
}

#[test]
fn a_revisions_account_of_each_finding_survives_a_round_trip() {
    let case = cases_root().join("RunRecord/valid/revision-with-finding-accounts.json");
    let record: RunRecord =
        serde_json::from_str(&fs::read_to_string(case).expect("a case")).expect("a record");
    assert_eq!(record.finding_accounts.len(), 2);
    assert_eq!(record.finding_accounts[0].changed, "added the missing step");
    assert_ne!(record.finding_accounts[1].cannot, "");

    let again: RunRecord =
        serde_json::from_str(&serde_json::to_string(&record).expect("written")).expect("read");
    assert_eq!(again, record);
}

#[test]
fn a_runs_diagnosis_survives_a_round_trip() {
    let case = cases_root().join("RunRecord/valid/failed-with-a-diagnosis.json");
    let record: RunRecord =
        serde_json::from_str(&fs::read_to_string(case).expect("a case")).expect("a record");
    let found = record.diagnosis.as_ref().expect("a diagnosis");
    assert_eq!(found.cause, "tests-too-slow");
    assert!(found.harness);

    let again: RunRecord =
        serde_json::from_str(&serde_json::to_string(&record).expect("written")).expect("read");
    assert_eq!(again, record);
}

#[test]
fn a_runs_skill_judgements_survive_a_round_trip() {
    let case = cases_root().join("RunRecord/valid/completed-with-skill-judgements.json");
    let record: RunRecord =
        serde_json::from_str(&fs::read_to_string(case).expect("a case")).expect("a record");
    assert!(record.workload.as_ref().expect("a workload").judge_skills);
    assert_eq!(record.skill_judgements.len(), 2);
    assert_eq!(record.skill_judgements[0].verdict, "followed");
    assert_eq!(
        record.skill_judgements[0].evidence,
        "I wrote the failing test first."
    );
    assert_eq!(record.skill_judgements[1].evidence, "");

    let again: RunRecord =
        serde_json::from_str(&serde_json::to_string(&record).expect("written")).expect("read");
    assert_eq!(again, record);
}

#[test]
fn a_runs_action_judgements_survive_a_round_trip() {
    let case = cases_root().join("RunRecord/valid/failed-with-action-judgements.json");
    let record: RunRecord =
        serde_json::from_str(&fs::read_to_string(case).expect("a case")).expect("a record");
    assert!(record.workload.as_ref().expect("a workload").judge_actions);
    assert_eq!(record.action_judgements.len(), 2);
    assert_eq!(record.action_judgements[0].verdict, "serves");
    assert_eq!(record.action_judgements[1].index, 1);
    assert_eq!(record.action_judgements[1].kind, "shell");
    assert_eq!(record.action_judgements[1].verdict, "side_effect");
    assert_eq!(record.refused[0].layer, "inputs");

    let again: RunRecord =
        serde_json::from_str(&serde_json::to_string(&record).expect("written")).expect("read");
    assert_eq!(again, record);
}

#[test]
fn context_use_survives_a_round_trip_and_an_absent_share_stays_absent() {
    use contracts::v1alpha1::ContextUse;

    let base = fs::read_to_string(cases_root().join("RunRecord/valid/timed-out.json")).unwrap();
    let mut record: RunRecord = serde_json::from_str(&base).unwrap();
    assert!(
        record.context_use.is_none(),
        "a record without it reads as unknown"
    );

    record.context_use = Some(ContextUse {
        requests: 3,
        peak_input_tokens: 2505,
        input_tokens: 12,
        cache_creation_tokens: 3400,
        cache_read_tokens: 3000,
        cache_read_share: None,
        compactions: 0,
    });
    let text = serde_json::to_string(&record).unwrap();
    assert!(text.contains("\"contextUse\""), "camelCase key: {text}");
    assert!(
        text.contains("\"peakInputTokens\":\"2505\""),
        "uint64 as a string: {text}"
    );
    assert!(
        !text.contains("cacheReadShare"),
        "an absent share is not a zero: {text}"
    );
    let back: RunRecord = serde_json::from_str(&text).unwrap();
    assert_eq!(back.context_use, record.context_use);
}

#[test]
fn an_interactive_session_survives_a_round_trip_and_an_absent_exit_stays_absent() {
    let text = fs::read_to_string(
        cases_root().join("RunRecord/valid/completed-with-an-interactive-session.json"),
    )
    .unwrap();
    let record: RunRecord = serde_json::from_str(&text).unwrap();
    assert_eq!(record.interactive_sessions.len(), 2);
    let first = &record.interactive_sessions[0];
    assert_eq!(first.os_user, "erin");
    assert_eq!(first.github_login, "erinversfeldcodes");
    assert_eq!(first.seconds, 450);
    assert_eq!(first.exit_code, Some(0));
    assert_eq!(first.turns_by, "person");
    assert_eq!(first.process, 4242);
    assert_eq!(record.interactive_sessions[1].exit_code, None);

    let again = serde_json::to_string(&record).unwrap();
    assert!(again.contains("\"interactiveSessions\""), "{again}");
    let back: RunRecord = serde_json::from_str(&again).unwrap();
    assert_eq!(back.interactive_sessions, record.interactive_sessions);
}

/// The words of a sitting are never in the record. The message has the fields that say who,
/// when and for how long, and nothing that could hold what was typed, what was answered or a
/// credential: a field added to it must be added here, in sight of whoever reviews that.
#[test]
fn an_interactive_session_has_no_field_that_could_carry_the_transcript_or_a_token() {
    let proto = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../proto/hephaestium/v1alpha1/run_record.proto"),
    )
    .unwrap();
    let body = proto
        .split("message InteractiveSession {")
        .nth(1)
        .and_then(|rest| rest.split("\n}\n").next())
        .expect("the message");
    let mut names: Vec<&str> = body
        .lines()
        .map(str::trim)
        .filter(|line| !line.starts_with("//") && line.contains(" = "))
        .filter_map(|line| line.split(" = ").next()?.split_whitespace().last())
        .collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "ended_at",
            "exit_code",
            "github_login",
            "os_user",
            "process",
            "seconds",
            "started_at",
            "turns_by"
        ]
    );
}
