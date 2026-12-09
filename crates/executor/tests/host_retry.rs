//! A passing failure of the code host does not fail a run that has finished its work. The
//! stand-in `gh` counts its calls and answers as each test scripts; the pauses between tries
//! are shortened to a millisecond.

mod common;

use std::os::unix::fs::PermissionsExt as _;

use common::{IDENTITY, Ran, agent_script, finished, manifest, rig, run_with_env, workload};
use contracts::v1alpha1::finished::Outcome;

const URL: &str = "https://github.com/erinversfeldcodes/gazebolang/pull/77";

/// Run a delivery with a `gh` whose `pr create` behaves as `create` says (shell, given the
/// number of the call in `$n`) and whose `pr list` behaves as `list` says. Returns the run and
/// how many times `pr create` and `pr list` were called.
fn deliver(name: &str, create: &str, list: &str) -> (Ran, usize, usize) {
    let rig = rig(name, &manifest(&[]));
    let seen = rig.scratch.path("calls");
    std::fs::create_dir_all(&seen).expect("a directory");
    let script = format!(
        "#!/bin/sh\n\
         if [ \"$1 $2\" = 'pr create' ]; then echo x >> {seen}/create; n=$(wc -l < {seen}/create); {create}; fi\n\
         if [ \"$1 $2\" = 'pr list' ]; then echo x >> {seen}/list; {list}; fi\n\
         exit 0\n",
        seen = seen.display(),
    );
    let gh = rig.scratch.path("gh");
    std::fs::write(&gh, script).expect("a script");
    std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).expect("to chmod");
    let args = [
        "--agent-command".to_owned(),
        serde_json::json!(["sh", "-c", agent_script("")]).to_string(),
        "--gh".to_owned(),
        gh.display().to_string(),
        "--deliver".to_owned(),
    ];
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut env = IDENTITY.to_vec();
    env.push(("HEPH_HOST_RETRY_UNIT_MS", "1"));
    let commit = rig.commit.clone();
    let scratch = rig.scratch;
    let ran = run_with_env(scratch, &workload(&commit), None, &refs, &env);
    let count = |file: &str| {
        std::fs::read_to_string(ran.scratch.path(&format!("calls/{file}")))
            .map_or(0, |text| text.lines().count())
    };
    let (created, listed) = (count("create"), count("list"));
    (ran, created, listed)
}

#[test]
fn a_504_on_the_first_two_calls_and_success_on_the_third_ends_with_the_pull_request_open() {
    let (ran, created, _) = deliver(
        "retry-504",
        &format!(
            "if [ \"$n\" -lt 3 ]; then echo 'HTTP 504: Gateway Timeout' >&2; exit 1; fi; echo {URL}"
        ),
        "exit 0",
    );
    assert_eq!(
        finished(&ran.events()).0,
        Outcome::Completed,
        "{}",
        ran.stderr()
    );
    assert_eq!(created, 3, "{}", ran.stderr());
    assert!(ran.stderr().contains("trying again"), "{}", ran.stderr());
}

#[test]
fn a_failure_that_is_not_passing_is_not_retried() {
    let (ran, created, _) = deliver(
        "retry-422",
        "echo 'HTTP 422: Validation Failed' >&2; exit 1",
        "exit 0",
    );
    assert_ne!(
        finished(&ran.events()).0,
        Outcome::Completed,
        "{}",
        ran.stderr()
    );
    assert_eq!(created, 1, "{}", ran.stderr());
}

#[test]
fn a_refusal_that_quotes_a_word_of_a_passing_failure_is_still_a_refusal_and_is_not_retried() {
    // The host's own status says the call was refused; a title that mentions a timeout is
    // not a timeout.
    let (ran, created, _) = deliver(
        "retry-422-quoting",
        "echo 'HTTP 422: Validation Failed (title: handle the timeout and the connection reset)' >&2; exit 1",
        "exit 0",
    );
    assert_ne!(
        finished(&ran.events()).0,
        Outcome::Completed,
        "{}",
        ran.stderr()
    );
    assert_eq!(created, 1, "{}", ran.stderr());
}

#[test]
fn a_pull_request_opened_despite_an_error_is_found_and_not_opened_again() {
    let (ran, created, listed) = deliver(
        "retry-found",
        "touch \"$(dirname \"$0\")/opened\"; echo 'HTTP 504: Gateway Timeout' >&2; exit 1",
        &format!("[ -e \"$(dirname \"$0\")/opened\" ] && echo {URL}"),
    );
    assert_eq!(
        finished(&ran.events()).0,
        Outcome::Completed,
        "{}",
        ran.stderr()
    );
    assert_eq!(created, 1, "{}", ran.stderr());
    assert_eq!(listed, 1, "{}", ran.stderr());
    assert_eq!(
        ran.record()
            .pull_request
            .as_ref()
            .expect("a pull request")
            .number,
        77
    );
}

#[test]
fn a_pull_request_that_still_cannot_be_opened_after_the_tries_leaves_the_branch_to_be_opened() {
    let (ran, created, _) = deliver(
        "retry-spent",
        "echo 'HTTP 504: Gateway Timeout' >&2; exit 1",
        "exit 0",
    );

    let (outcome, reason) = finished(&ran.events());
    assert_eq!(
        outcome,
        Outcome::PushedWithoutPullRequest,
        "{}",
        ran.stderr()
    );
    assert!(reason.contains("504"), "{reason}");
    assert_eq!(created, 3);
    let record = ran.record();
    assert!(record.pull_request.is_none());
    let pushed = record.pushed_branch.expect("the branch is kept");
    assert!(pushed.branch.starts_with("heph/"), "{}", pushed.branch);
    assert_ne!(pushed.title, "");
    assert!(pushed.body.contains("Approved by"), "{}", pushed.body);
}

#[test]
fn a_refusal_to_open_the_pull_request_fails_the_run_and_keeps_the_branch_for_a_re_approval() {
    let (ran, _, _) = deliver(
        "retry-refused-kept",
        "echo 'HTTP 422: Validation Failed' >&2; exit 1",
        "exit 0",
    );

    let (outcome, reason) = finished(&ran.events());
    assert_eq!(outcome, Outcome::Failed);
    assert!(reason.contains("without running the agent"), "{reason}");
    assert!(ran.record().pushed_branch.is_some());
}
