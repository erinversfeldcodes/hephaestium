//! What an agent may propose besides its change, and how it may end a run that cannot be mended
//! inside the ticket. The follow-up file is read, bounded and carried in the record; nothing in
//! it is filed by the agent, and a file that cannot be read is a note and never a failure.
//! A resolution of `blocked` ends the run blocked with the agent's reason, for a person.

mod common;

use common::{
    IDENTITY, agent_script, finished, git, manifest, rig, run, run_with_env, stand_in_gh, workload,
};
use contracts::v1alpha1::finished::Outcome;
use serde_json::{Value, json};

fn delivered(name: &str, extra: &str) -> common::Ran {
    run(
        rig(name, &manifest(&[])),
        &agent_script(extra),
        true,
        0,
        &IDENTITY,
    )
    .0
}

fn writing(file: &str, text: &str) -> String {
    format!("printf '%s' '{}' > {file};", text.replace('\'', "'\\''"))
}

#[test]
fn an_entry_the_agent_leaves_is_carried_in_the_record_and_the_run_still_completes() {
    let list = json!([{
        "title": "The retry loop spins on an empty token",
        "reproduce": "Run the client with an empty token and watch the CPU.",
        "cause": "The length is checked after the first attempt.",
        "fix": "Check before the loop."
    }]);

    let ran = delivered(
        "followups-one",
        &writing(".heph-followups", &list.to_string()),
    );

    assert_eq!(
        finished(&ran.events()).0,
        Outcome::Completed,
        "{}",
        ran.stderr()
    );
    let record = ran.record();
    assert_eq!(record.follow_ups.len(), 1);
    assert_eq!(
        record.follow_ups[0].title,
        "The retry loop spins on an empty token"
    );
    assert_eq!(record.follow_ups[0].proposed_fix, "Check before the loop.");
    assert_eq!(record.follow_ups_note, "");
}

#[test]
fn the_file_is_never_part_of_the_change() {
    let list = json!([{"title": "t", "reproduce": "r"}]);

    let (ran, source, _) = run(
        rig("followups-not-committed", &manifest(&[])),
        &agent_script(&writing(".heph-followups", &list.to_string())),
        true,
        0,
        &IDENTITY,
    );

    assert_eq!(
        finished(&ran.events()).0,
        Outcome::Completed,
        "{}",
        ran.stderr()
    );
    let branch = git(
        &source,
        &["branch", "--list", "heph/*", "--format=%(refname:short)"],
    );
    let files = git(
        &source,
        &[
            "ls-tree",
            "-r",
            "--name-only",
            branch.lines().next().unwrap_or("main"),
        ],
    );
    assert!(!files.contains(".heph-followups"), "{files}");
}

#[test]
fn six_entries_are_cut_to_five_and_the_record_says_so() {
    let entry = json!({"title": "t", "reproduce": "r"});
    let list = Value::Array(vec![entry; 6]);

    let ran = delivered(
        "followups-six",
        &writing(".heph-followups", &list.to_string()),
    );

    assert_eq!(
        finished(&ran.events()).0,
        Outcome::Completed,
        "{}",
        ran.stderr()
    );
    let record = ran.record();
    assert_eq!(record.follow_ups.len(), 5);
    assert!(
        record
            .follow_ups_note
            .contains("1 more entry was not taken"),
        "{}",
        record.follow_ups_note
    );
}

#[test]
fn a_file_that_is_not_a_list_is_ignored_with_a_note_and_is_not_a_failure() {
    let ran = delivered(
        "followups-bad",
        &writing(".heph-followups", "this is not json"),
    );

    assert_eq!(
        finished(&ran.events()).0,
        Outcome::Completed,
        "{}",
        ran.stderr()
    );
    let record = ran.record();
    assert_eq!(record.follow_ups.len(), 0);
    assert!(
        record.follow_ups_note.contains("ignored"),
        "{}",
        record.follow_ups_note
    );
}

#[test]
fn an_entry_that_asks_for_a_label_carries_the_request_so_the_ticket_can_say_it_was_not_applied() {
    let list = json!([{"title": "t", "reproduce": "r", "labels": ["heph:ready", "bug"]}]);

    let ran = delivered(
        "followups-label",
        &writing(".heph-followups", &list.to_string()),
    );

    assert_eq!(
        ran.record().follow_ups[0].requested_labels,
        ["heph:ready", "bug"]
    );
}

#[test]
fn text_in_an_entry_that_looks_like_a_secret_is_taken_out_before_it_is_kept() {
    let list = json!([{"title": "t", "reproduce": "r", "cause": "the token ghp_abcdefghijklmnopqrstuvwxyz0123456789 leaks"}]);

    let ran = delivered(
        "followups-secret",
        &writing(".heph-followups", &list.to_string()),
    );

    let cause = &ran.record().follow_ups[0].cause;
    assert!(!cause.contains("ghp_"), "{cause}");
}

#[test]
fn the_prompt_tells_the_agent_the_follow_up_file_and_the_blocked_resolution_exist() {
    use executor::adapter::Adapter;
    let plan = executor::claude_code::ClaudeCode.plan(
        &common::parsed_workload(|_| {}),
        std::path::Path::new("/work/run-1"),
    );
    let prompt = &plan.stdin;

    assert!(
        prompt.contains("/work/run-1/.heph-followups") && prompt.contains(".heph-question"),
        "the follow-up file is told beside the question file: {prompt}"
    );
    assert!(
        prompt.contains("blocked: "),
        "the blocked resolution is told: {prompt}"
    );
}

// A revision, as the revision tests make one.
const PR_BRANCH: &str = "heph/12-an-earlier-title-of-the-ticket";
const PULL: &str = "https://github.com/erinversfeldcodes/gazebolang/pull/52";

fn revision_rig(name: &str) -> (common::Rig, String) {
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
        "pullRequestUrl": PULL,
        "branch": PR_BRANCH,
        "attempt": 1,
        "failures": [{"name": "audit", "result": "failure", "excerpt": "advisory in a crate the change did not touch"}]
    });
    value
}

fn revise(name: &str, script: &str) -> (common::Ran, std::path::PathBuf) {
    let (rig, head) = revision_rig(name);
    let gh = stand_in_gh(&rig.scratch, 0);
    let arguments = [
        "--agent-command".to_owned(),
        common::agent_command(script),
        "--gh".to_owned(),
        gh.display().to_string(),
        "--deliver".to_owned(),
    ];
    let refs: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let ran = run_with_env(rig.scratch, &revising(&head), None, &refs, &IDENTITY);
    (ran, rig.source)
}

fn ended(ran: &common::Ran) -> (Outcome, String, String) {
    match ran.events().last().and_then(|e| e.kind.clone()) {
        Some(contracts::v1alpha1::event::Kind::Finished(done)) => (
            Outcome::try_from(done.outcome).expect("a known outcome"),
            done.reason,
            done.question,
        ),
        other => panic!("the stream does not end with finished: {other:?}"),
    }
}

fn says(text: &str) -> String {
    format!("echo '{}'", json!({"agentMessage": {"text": text}}))
}

#[test]
fn a_revision_that_ends_blocked_ends_the_run_blocked_with_the_reason_and_pushes_nothing() {
    let script = format!(
        "printf 'blocked: the audit fails on an advisory in a crate this change does not touch; fixing it means a dependency bump outside the ticket' > .heph-resolution; {}",
        says("The failing audit is not caused by this change.")
    );

    let (ran, source) = revise("blocked-revision", &script);

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    let (outcome, reason, asked) = ended(&ran);
    assert_eq!(outcome, Outcome::Blocked, "{reason}");
    assert!(
        asked.contains("an advisory in a crate this change does not touch"),
        "{asked}"
    );
    assert!(reason.contains("not caused by the change"), "{reason}");
    assert_eq!(ran.record().question, asked);
    assert!(
        git(&source, &["rev-parse", PR_BRANCH]).len() > 6,
        "the branch is as it was"
    );
    assert!(
        !ran.events().iter().any(|e| matches!(
            e.kind,
            Some(contracts::v1alpha1::event::Kind::PullRequestOpened(_))
        )),
        "nothing was delivered"
    );
}

#[test]
fn blocked_with_no_reason_still_blocks_and_says_none_was_given() {
    let (ran, _) = revise(
        "blocked-bare",
        &format!("printf 'blocked\\n' > .heph-resolution; {}", says("x")),
    );

    let (outcome, _, asked) = ended(&ran);
    assert_eq!(outcome, Outcome::Blocked, "{}", ran.stderr());
    assert!(asked.contains("gave no reason"), "{asked}");
}

#[test]
fn a_resolution_of_partial_or_complete_on_a_revision_is_not_blocked() {
    for (name, text) in [
        ("complete", "complete"),
        ("partial", "partial: the audit remains"),
    ] {
        let script = format!(
            "mkdir -p web; echo second > web/second.txt; printf 'fix: second\\n' > .heph-commit-message; printf '{text}' > .heph-resolution; {}",
            says("done")
        );

        let (ran, _) = revise(&format!("not-blocked-{name}"), &script);

        assert_eq!(
            ended(&ran).0,
            Outcome::Completed,
            "{name}: {}",
            ran.stderr()
        );
    }
}

#[test]
fn a_blocked_resolution_on_an_implementation_that_changed_files_blocks_and_delivers_nothing() {
    let script = agent_script(
        "printf 'blocked: the change needs a secret rotated, which is outside the ticket' > .heph-resolution; ",
    );

    let (ran, source, _) = run(
        rig("blocked-implementation", &manifest(&[])),
        &script,
        true,
        0,
        &IDENTITY,
    );

    let (outcome, _, asked) = ended(&ran);
    assert_eq!(outcome, Outcome::Blocked, "{}", ran.stderr());
    assert!(asked.contains("a secret rotated"), "{asked}");
    assert!(
        git(&source, &["branch", "--list", "heph/*"]).is_empty(),
        "the diff was not pushed"
    );
}

#[test]
fn a_question_the_agent_also_wrote_is_asked_and_the_resolution_does_not_replace_it() {
    let script = agent_script(
        "printf 'blocked: because' > .heph-resolution; printf 'Which one?' > .heph-question;",
    );

    let (ran, _, _) = run(
        rig("blocked-and-question", &manifest(&[])),
        &script,
        true,
        0,
        &IDENTITY,
    );

    assert_eq!(ended(&ran).2, "Which one?");
}
