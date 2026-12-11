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
    first_with(name, &manifest(&[]), change)
}

/// As `first`, for a repository whose manifest is this.
fn first_with(name: &str, manifest_text: &str, change: bool) -> First {
    let rig = rig(name, manifest_text);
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
    // A delivery of work already done started no agent, so it names no session of its own.
    assert_eq!(record.agent_session, None);
    assert_eq!(
        times_the_agent_ran(&agent_ran),
        1,
        "the agent was run again"
    );
}

#[test]
fn the_checks_the_run_would_make_are_made_again_before_it_is_delivered() {
    let marks = std::env::temp_dir().join(format!("heph-resume-gate-{}", std::process::id()));
    let _ = std::fs::remove_file(&marks);
    let manifest_text = format!(
        "{}\n[gates.mark]\nrun = [\"sh\", \"-c\", \"echo ran >> {}\"]\ntimeout_seconds = 30\n",
        manifest(&[]),
        marks.display()
    );
    let first = first_with("resume-gates", &manifest_text, true);
    assert_eq!(
        times_the_agent_ran(&marks),
        1,
        "the gate ran in the first run"
    );
    assert_eq!(finished(&first.ran.events()).0, Outcome::Failed);

    let ran = resume(first);

    assert_eq!(
        finished(&ran.events()).0,
        Outcome::Completed,
        "{}",
        ran.stderr()
    );
    assert_eq!(times_the_agent_ran(&marks), 2, "and again before delivery");
    let _ = std::fs::remove_file(&marks);
}

#[test]
fn a_gate_that_fails_on_resume_stops_the_delivery() {
    let manifest_text = format!(
        "{}\n[gates.fails]\nrun = [\"sh\", \"-c\", \"test -f never-there\"]\ntimeout_seconds = 30\n",
        manifest(&[])
    );
    // Delivery fails first for the host, not the gate: the gate would fail the first run, so the
    // first run is made without it and the manifest is changed in the workspace afterwards.
    let first = first("resume-gate-fails", true);
    let checkout = checkout(&first);
    std::fs::write(checkout.join(".athenaeum/manifest.toml"), manifest_text).expect("a manifest");
    git(&checkout, &["add", "-A"]);
    git(
        &checkout,
        &["commit", "-q", "-m", "chore: a gate that fails"],
    );

    let ran = resume(first);

    assert_eq!(
        finished(&ran.events()).0,
        Outcome::Failed,
        "{}",
        ran.stderr()
    );
    assert!(ran.record().pull_request.is_none(), "nothing was delivered");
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

#[test]
fn a_delivery_resumed_in_a_repository_with_a_branch_template_stays_on_the_templated_branch() {
    let manifest_text = format!(
        "{}\n[branch]\ntemplate = \"team/{{key}}-{{slug}}\"\n",
        manifest(&[])
    );
    let first = first_with("resume-template", &manifest_text, true);
    let checkout = checkout(&first);
    let before = git(&checkout, &["rev-parse", "--abbrev-ref", "HEAD"]);
    let before = before.trim().to_owned();
    assert!(before.starts_with("team/"), "the first run is on {before}");

    let ran = resume(first);

    let (outcome, reason) = finished(&ran.events());
    assert_eq!(outcome, Outcome::Completed, "{reason}");
    let after = git(&checkout, &["rev-parse", "--abbrev-ref", "HEAD"]);
    assert_eq!(after.trim(), before);
    let default_named = git(&checkout, &["branch", "--list", "heph/*"]);
    assert!(
        default_named.trim().is_empty(),
        "the default-named branch was made: {default_named}"
    );
}
