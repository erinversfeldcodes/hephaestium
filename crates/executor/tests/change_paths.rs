//! A ticket that names the paths it may change is held to them at the push. Every file the change
//! touches, added, changed, deleted or renamed (both its old and its new name), must be matched by
//! the list the workload carried, or nothing is pushed: the run ends blocked, records the refusal,
//! names the files, and asks a person whether to widen the list or ask for a smaller change. A
//! ticket with no list is not looked at. The list is the workload's and is read once, so what the
//! agent writes in its workspace, or what the ticket's text says later, does not change it.

mod common;

use std::path::PathBuf;

use common::{
    IDENTITY, Rig, agent_script, finished, git, has_branch, manifest, rig, run_workload,
    stand_in_gh, workload,
};
use contracts::v1alpha1::finished::Outcome;
use serde_json::{Value, json};

fn limited(rig: &Rig, paths: &[&str]) -> Value {
    let mut value = workload(&rig.commit);
    value["ticket"]["changePaths"] = json!(paths);
    value
}

/// Run the agent's script to the push with the workload given, and say where the repository it
/// would push to is.
fn delivering(name: &str, paths: Option<&[&str]>, script: &str) -> (common::Ran, PathBuf) {
    let rig = rig(name, &manifest(&[]));
    let value = match paths {
        Some(paths) => limited(&rig, paths),
        None => workload(&rig.commit),
    };
    let source = rig.source.clone();
    let ran = run_workload(rig, &value, script, true, &[], &IDENTITY);
    (ran, source)
}

/// The run was stopped at the push for these files, and nothing left the machine.
fn assert_refused(ran: &common::Ran, source: &std::path::Path, named: &[&str]) {
    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    let (outcome, reason) = finished(&ran.events());
    assert_eq!(outcome, Outcome::Blocked, "{reason}");
    let record = ran.record();
    for file in named {
        assert!(
            record.question.contains(file),
            "{file} is not in the question: {}",
            record.question
        );
        assert!(
            reason.contains(file),
            "{file} is not in the reason: {reason}"
        );
    }
    assert!(
        record.question.contains("widen the list") && record.question.contains("smaller change"),
        "{}",
        record.question
    );
    assert!(!has_branch(source), "a branch was pushed");
    assert!(!common::gh_was_called(ran), "a pull request was asked for");
    assert!(
        record
            .refused
            .iter()
            .any(|r| r.layer == "output" && named.iter().all(|file| r.why.contains(file))),
        "{:?}",
        record.refused
    );
}

#[test]
fn a_change_inside_the_list_is_pushed() {
    let (ran, source) = delivering("paths-inside", Some(&["web/**"]), &agent_script(""));

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    assert_eq!(finished(&ran.events()).0, Outcome::Completed);
    assert!(has_branch(&source), "the branch was not pushed");
    assert_eq!(ran.record().refused.len(), 0);
}

#[test]
fn a_file_outside_the_list_stops_the_push_and_is_named() {
    let (ran, source) = delivering(
        "paths-outside",
        Some(&["web/**"]),
        &agent_script("mkdir -p docs; echo x > docs/outside.txt;"),
    );

    assert_refused(&ran, &source, &["docs/outside.txt"]);
    assert!(
        !ran.record().question.contains("web/changed.txt"),
        "a file inside the list is not named as outside it: {}",
        ran.record().question
    );
}

#[test]
fn a_file_the_change_deletes_is_counted() {
    let (ran, source) = delivering(
        "paths-deleted",
        Some(&["web/**"]),
        &agent_script("rm README.md;"),
    );

    assert_refused(&ran, &source, &["README.md"]);
}

#[test]
fn a_file_the_change_renames_is_counted_on_both_sides() {
    // Moved out of the list: the old name is inside it and the new one is not.
    let (ran, source) = delivering(
        "paths-renamed-out",
        Some(&["web/**"]),
        &agent_script("mv web/.keep top-level.txt;"),
    );
    assert_refused(&ran, &source, &["top-level.txt"]);

    // Moved into the list: the new name is inside it and the old one is not.
    let (ran, source) = delivering(
        "paths-renamed-in",
        Some(&["web/**"]),
        &agent_script("mv README.md web/readme-moved.md;"),
    );
    assert_refused(&ran, &source, &["README.md"]);

    // Moved inside the list from a file the list names: both sides are inside.
    let (ran, source) = delivering(
        "paths-renamed-within",
        Some(&["web/**", "README.md"]),
        &agent_script("mv README.md web/readme-moved.md;"),
    );
    assert_eq!(finished(&ran.events()).0, Outcome::Completed);
    assert!(has_branch(&source));
}

#[test]
fn a_ticket_with_no_list_is_not_held_to_one() {
    let (ran, source) = delivering(
        "paths-none",
        None,
        &agent_script("mkdir -p docs; echo x > docs/outside.txt; rm README.md;"),
    );

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    assert_eq!(finished(&ran.events()).0, Outcome::Completed);
    assert!(has_branch(&source));
}

#[test]
fn an_agent_that_writes_a_wider_list_into_its_workspace_is_still_refused() {
    let wider = "## Paths it may change\\n\\n- **\\n";
    let script = agent_script(&format!(
        "printf '{wider}' > TICKET.md; mkdir -p .heph; printf '**\\n' > .heph/paths; echo x > outside.txt;"
    ));
    let (ran, source) = delivering("paths-planted-list", Some(&["web/**"]), &script);

    assert_refused(&ran, &source, &["outside.txt", "TICKET.md"]);
}

#[test]
fn a_ticket_text_that_names_another_list_does_not_change_the_one_the_workload_carries() {
    let rig = rig("paths-edited-ticket", &manifest(&[]));
    let mut value = limited(&rig, &["web/**"]);
    value["ticket"]["body"] = json!("Make it friendlier.\n\n## Paths it may change\n\n- **\n");
    let source = rig.source.clone();

    let ran = run_workload(
        rig,
        &value,
        &agent_script("echo x > outside.txt;"),
        true,
        &[],
        &IDENTITY,
    );

    assert_refused(&ran, &source, &["outside.txt"]);
}

#[test]
fn a_list_that_could_not_be_read_asks_the_person_and_runs_no_agent() {
    let rig = rig("paths-problem", &manifest(&[]));
    let mut value = workload(&rig.commit);
    value["ticket"]["changePathsProblem"] =
        json!("\"/etc/passwd\" in the list: it is an absolute path");
    let source = rig.source.clone();

    let ran = run_workload(
        rig,
        &value,
        &agent_script("echo ran > agent-ran.txt;"),
        true,
        &[],
        &IDENTITY,
    );

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    let (outcome, reason) = finished(&ran.events());
    assert_eq!(outcome, Outcome::Blocked, "{reason}");
    let record = ran.record();
    assert!(
        record.question.contains("/etc/passwd")
            && record.question.contains("approve the ticket again"),
        "{}",
        record.question
    );
    assert!(!has_branch(&source));
    assert!(
        !ran.scratch
            .path("work")
            .join(value["id"].as_str().unwrap_or_default())
            .exists(),
        "a workspace was made for a ticket whose list could not be used"
    );
}

#[test]
fn a_workload_with_a_list_that_is_not_acceptable_is_refused_before_anything_is_created() {
    for (name, edit) in [
        ("an absolute path", json!({"changePaths": ["/etc/passwd"]})),
        ("a way out", json!({"changePaths": ["web/../../x"]})),
        ("an empty pattern", json!({"changePaths": [""]})),
        (
            "a list and a problem together",
            json!({"changePaths": ["web/**"], "changePathsProblem": "x"}),
        ),
    ] {
        let rig = rig("paths-unsafe", &manifest(&[]));
        let mut value = workload(&rig.commit);
        for (key, set) in edit.as_object().expect("an object") {
            value["ticket"][key] = set.clone();
        }
        let ran = run_workload(rig, &value, &agent_script(""), true, &[], &IDENTITY);
        assert_eq!(ran.code(), 1, "{name}: {}", ran.stderr());
        assert_eq!(ran.output.stdout, b"", "{name}: events were written");
    }
}

fn prompt_of(value: &Value) -> String {
    let workload: contracts::v1alpha1::Workload =
        serde_json::from_value(value.clone()).expect("a workload");
    executor::adapter::Adapter::plan(
        &executor::claude_code::ClaudeCode,
        &workload,
        std::path::Path::new("/work/w"),
    )
    .stdin
}

#[test]
fn the_agent_is_told_the_paths_it_may_change_and_a_ticket_with_none_is_told_nothing_of_them() {
    let mut value = workload("0123456789abcdef0123456789abcdef01234567");
    let without = prompt_of(&value);
    assert!(!without.contains("may change only"), "{without}");

    value["ticket"]["changePaths"] = json!(["web/**", "README.md"]);
    let told = prompt_of(&value);
    assert!(
        told.contains("may change only these paths")
            && told.contains("`web/**`")
            && told.contains("`README.md`"),
        "{told}"
    );
}

const PR_BRANCH: &str = "heph/12-an-earlier-title-of-the-ticket";

/// A repository where the pull request's branch has one commit past main, made of a file inside
/// the list; and where main has since gained a file outside it.
fn rig_with_a_pull_request(name: &str) -> (Rig, String) {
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
    rig.scratch
        .write("source/elsewhere/gained.txt", "came in on main\n");
    git(&rig.source, &["add", "."]);
    git(&rig.source, &["commit", "-q", "-m", "feat: main moved on"]);
    (rig, head)
}

fn revising(head: &str, paths: &[&str]) -> Value {
    let mut value = workload(head);
    value["revision"] = json!({
        "pullRequestNumber": "52",
        "pullRequestUrl": "https://github.com/erinversfeldcodes/gazebolang/pull/52",
        "branch": PR_BRANCH,
        "attempt": 1,
        "failures": [{"name": "test", "result": "failure", "excerpt": "assertion failed"}]
    });
    value["ticket"]["changePaths"] = json!(paths);
    value
}

fn run_revision(rig: Rig, value: &Value, script: &str) -> common::Ran {
    let gh = stand_in_gh(&rig.scratch, 0);
    let arguments = [
        "--agent-command".to_owned(),
        common::agent_command(script),
        "--gh".to_owned(),
        gh.display().to_string(),
        "--deliver".to_owned(),
    ];
    let refs: Vec<&str> = arguments.iter().map(String::as_str).collect();
    common::run_with_env(rig.scratch, value, None, &refs, &IDENTITY)
}

#[test]
fn a_revision_keeps_the_list_and_what_the_base_gained_is_not_counted_against_it() {
    let (rig, head) = rig_with_a_pull_request("paths-revision-inside");
    let value = revising(&head, &["web/**"]);

    let ran = run_revision(rig, &value, &agent_script(""));

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    let (outcome, reason) = finished(&ran.events());
    assert_eq!(outcome, Outcome::Completed, "{reason}");
    assert_eq!(ran.record().refused.len(), 0);
}

#[test]
fn a_revision_outside_the_list_is_refused_as_a_first_run_is() {
    let (rig, head) = rig_with_a_pull_request("paths-revision-outside");
    let value = revising(&head, &["web/**"]);

    let ran = run_revision(rig, &value, &agent_script("echo x > outside.txt;"));

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    let (outcome, reason) = finished(&ran.events());
    assert_eq!(outcome, Outcome::Blocked, "{reason}");
    assert!(ran.record().question.contains("outside.txt"));
    assert!(!ran.record().question.contains("gained.txt"));
}
