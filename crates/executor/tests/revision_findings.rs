//! A revision started by blocking review findings says, for each, what it changed and what
//! shows it, before anything is pushed. One it says cannot be met is put to a person.

mod common;

use common::{
    IDENTITY, Ran, Rig, finished, git, manifest, rig, run_with_env, stand_in_gh, workload,
};
use contracts::v1alpha1::finished::Outcome;
use serde_json::{Value, json};
use std::fmt::Write as _;

const PR_BRANCH: &str = "heph/12-an-earlier-title-of-the-ticket";
const FIRST: &str = "spec review: Item 4 is not done";
const SECOND: &str = "rust review: An error is swallowed";

fn rig_with_branch(name: &str) -> (Rig, String) {
    let rig = rig(name, &manifest(&[]));
    git(&rig.source, &["switch", "-q", "-c", PR_BRANCH]);
    rig.scratch
        .write("source/web/first.txt", "the first attempt\n");
    git(&rig.source, &["add", "."]);
    git(
        &rig.source,
        &["commit", "-q", "-m", "fix: the first attempt"],
    );
    let head = git(&rig.source, &["rev-parse", "HEAD"]);
    git(&rig.source, &["switch", "-q", "main"]);
    (rig, head)
}

fn revising(head: &str) -> Value {
    let mut value = workload(head);
    value["revision"] = json!({
        "pullRequestNumber": "52",
        "pullRequestUrl": "https://github.com/erinversfeldcodes/gazebolang/pull/52",
        "branch": PR_BRANCH,
        "attempt": 1,
        "failures": [
            {"name": FIRST, "result": "needs_revision", "excerpt": "item 4"},
            {"name": SECOND, "result": "needs_revision", "excerpt": "src/lib.rs:3"}
        ]
    });
    value
}

fn met(finding: &str) -> Value {
    json!({"finding": finding, "changed": "added the missing step", "evidence": "test x passes"})
}

fn cannot(finding: &str) -> Value {
    json!({"finding": finding, "cannot": "it needs a decision the ticket does not make"})
}

/// An agent that changes a file when `change`, and writes `accounts` when there are any.
fn agent(change: bool, accounts: Option<Value>) -> String {
    let mut script = String::new();
    if change {
        script.push_str("mkdir -p web; echo revised > web/second.txt; ");
    }
    script.push_str("printf 'fix: address the findings' > .heph-commit-message; ");
    if let Some(accounts) = accounts {
        // Writing into a string cannot fail.
        let _ = write!(script, "printf '%s' '{accounts}' > .heph-findings.json; ");
    }
    // Writing into a string cannot fail.
    let _ = write!(
        script,
        "echo '{}'",
        json!({"agentMessage": {"text": "done"}})
    );
    script
}

fn run(name: &str, script: &str) -> (Ran, std::path::PathBuf, String) {
    let (rig, head) = rig_with_branch(name);
    let gh = stand_in_gh(&rig.scratch, 0);
    let arguments = [
        "--agent-command".to_owned(),
        json!(["sh", "-c", script]).to_string(),
        "--gh".to_owned(),
        gh.display().to_string(),
        "--deliver".to_owned(),
    ];
    let refs: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let source = rig.source.clone();
    let ran = run_with_env(rig.scratch, &revising(&head), None, &refs, &IDENTITY);
    (ran, source, head)
}

fn pushed(source: &std::path::Path, head: &str) -> bool {
    git(source, &["rev-parse", PR_BRANCH]) != head
}

#[test]
fn a_finding_with_no_account_stops_the_push() {
    let (ran, source, head) = run("findings-missing", &agent(true, Some(json!([met(FIRST)]))));

    let (outcome, reason) = finished(&ran.events());
    assert_eq!(outcome, Outcome::Failed, "{}", ran.stderr());
    assert!(reason.contains("no account"), "{reason}");
    assert!(reason.contains(SECOND), "{reason}");
    assert!(!reason.contains(FIRST), "{reason}");
    assert!(!pushed(&source, &head), "nothing was pushed");
}

#[test]
fn an_account_of_every_finding_is_pushed_and_kept_in_the_record() {
    let (ran, source, head) = run(
        "findings-met",
        &agent(true, Some(json!([met(FIRST), met(SECOND)]))),
    );

    assert_eq!(
        finished(&ran.events()).0,
        Outcome::Completed,
        "{}",
        ran.stderr()
    );
    assert!(pushed(&source, &head));
    let kept = ran.record().finding_accounts;
    assert_eq!(kept.len(), 2);
    assert_eq!(kept[0].finding, FIRST);
    assert_eq!(kept[0].changed, "added the missing step");
    assert_eq!(kept[0].evidence, "test x passes");
    assert_eq!(kept[0].cannot, "");
    // The account is the run's, and no part of the change.
    assert!(!git(&source, &["ls-tree", "-r", "--name-only", PR_BRANCH]).contains(".heph"),);
}

#[test]
fn what_can_be_fixed_is_pushed_and_what_cannot_is_put_to_a_person() {
    let (ran, source, head) = run(
        "findings-cannot",
        &agent(true, Some(json!([met(FIRST), cannot(SECOND)]))),
    );

    let (outcome, _) = finished(&ran.events());
    assert_eq!(outcome, Outcome::Blocked, "{}", ran.stderr());
    assert!(pushed(&source, &head), "the fix that was made is pushed");
    let question = ran.record().question;
    assert!(question.contains(SECOND), "{question}");
    assert!(
        question.contains("it needs a decision the ticket does not make"),
        "{question}"
    );
    assert!(!question.contains(FIRST), "{question}");
}

#[test]
fn with_nothing_that_can_be_changed_the_question_is_asked_and_nothing_is_pushed() {
    let (ran, source, head) = run(
        "findings-none",
        &agent(false, Some(json!([cannot(FIRST), cannot(SECOND)]))),
    );

    assert_eq!(
        finished(&ran.events()).0,
        Outcome::Blocked,
        "{}",
        ran.stderr()
    );
    assert!(!pushed(&source, &head));
    assert!(ran.record().question.contains(FIRST));
}

#[test]
fn an_agent_that_left_no_account_is_asked_once_and_then_delivered() {
    // The first time it writes none; asked again, it writes them.
    let script = format!(
        "if [ -e ../asked ]; then printf '%s' '{accounts}' > .heph-findings.json; else touch ../asked; {first}; fi; echo '{done}'",
        accounts = json!([met(FIRST), met(SECOND)]),
        first = "mkdir -p web; echo revised > web/second.txt; printf 'fix: address the findings' > .heph-commit-message",
        done = json!({"agentMessage": {"text": "done"}})
    );

    let (ran, source, head) = run("findings-asked", &script);

    assert_eq!(
        finished(&ran.events()).0,
        Outcome::Completed,
        "{}",
        ran.stderr()
    );
    assert!(pushed(&source, &head));
}
