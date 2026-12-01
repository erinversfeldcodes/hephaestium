//! A run whose work is done and whose delivery failed is delivered from its workspace, with no
//! agent run.

mod common;

use std::path::{Path, PathBuf};

use common::{
    IDENTITY, Ran, command_for, finished, git, manifest, rig, run_with_env, stand_in_gh, workload,
};
use contracts::v1alpha1::finished::Outcome;
use serde_json::{Value, json};

/// An agent that notes each time it runs, makes a change and says what to commit.
fn agent(ran_file: &Path, change: bool) -> String {
    let change = if change {
        "mkdir -p web; echo changed > web/changed.txt; printf 'fix: a change' > .heph-commit-message;"
    } else {
        ""
    };
    format!(
        "echo ran >> '{}'; {change} echo '{}'",
        ran_file.display(),
        json!({"agentMessage": {"text": "done"}})
    )
}

struct First {
    ran: Ran,
    workload: Value,
    agent_ran: PathBuf,
    arguments: Vec<String>,
}

/// A run whose pull request the host refuses to open, with a change to deliver or without.
fn first(name: &str, change: bool) -> First {
    let rig = rig(name, &manifest(&[]));
    let agent_ran = rig.scratch.path("agent-ran");
    let gh = stand_in_gh(&rig.scratch, 1);
    let workload = workload(&rig.commit);
    let arguments = vec![
        "--agent-command".to_owned(),
        json!(["sh", "-c", agent(&agent_ran, change)]).to_string(),
        "--gh".to_owned(),
        gh.display().to_string(),
        "--deliver".to_owned(),
    ];
    let refs: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let ran = run_with_env(rig.scratch, &workload, None, &refs, &IDENTITY);
    First {
        ran,
        workload,
        agent_ran,
        arguments,
    }
}

fn checkout(first: &First) -> PathBuf {
    first
        .ran
        .scratch
        .path("work")
        .join(first.workload["id"].as_str().expect("an id"))
}

/// Run the executor again over the same workspace, delivering only, with a host that opens.
fn resume(first: First) -> Ran {
    stand_in_gh(&first.ran.scratch, 0);
    let mut arguments = first.arguments.clone();
    arguments.push("--resume-delivery".to_owned());
    let refs: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let output = command_for(&first.ran.scratch, &first.workload, None, &refs, &IDENTITY)
        .output()
        .expect("the executor");
    Ran {
        output,
        scratch: first.ran.scratch,
    }
}

fn times_the_agent_ran(at: &Path) -> usize {
    std::fs::read_to_string(at)
        .unwrap_or_default()
        .lines()
        .count()
}

#[test]
fn a_pushed_branch_with_no_pull_request_gains_one_and_the_agent_is_not_run() {
    let first = first("resume-pushed", true);
    assert_eq!(
        finished(&first.ran.events()).0,
        Outcome::Failed,
        "{}",
        first.ran.stderr()
    );
    assert!(first.ran.record().pull_request.is_none());
    let agent_ran = first.agent_ran.clone();

    let ran = resume(first);

    assert_eq!(
        finished(&ran.events()).0,
        Outcome::Completed,
        "{}",
        ran.stderr()
    );
    let record = ran.record();
    assert!(
        record
            .pull_request
            .expect("a pull request")
            .url
            .ends_with("/pull/77")
    );
    assert_eq!(record.resumed_from, record.workload_id);
    assert_eq!(
        times_the_agent_ran(&agent_ran),
        1,
        "the agent was run again"
    );
}

#[test]
fn a_workspace_with_nothing_to_deliver_is_refused_and_says_why() {
    let first = first("resume-clean", false);

    let ran = resume(first);

    let (outcome, reason) = finished(&ran.events());
    assert_eq!(outcome, Outcome::Failed, "{}", ran.stderr());
    assert!(reason.contains("nothing to deliver"), "{reason}");
}

#[test]
fn a_workspace_on_a_branch_that_is_not_the_runs_is_refused_and_says_which() {
    let first = first("resume-branch", true);
    git(&checkout(&first), &["switch", "-q", "-c", "someone-elses"]);

    let ran = resume(first);

    let (outcome, reason) = finished(&ran.events());
    assert_eq!(outcome, Outcome::Failed, "{}", ran.stderr());
    assert!(reason.contains("someone-elses"), "{reason}");
    assert!(reason.contains("not the run's"), "{reason}");
}
