//! A branch name follows the repository's own convention (#266): the manifest's `branch.template`,
//! read once before the agent starts, with `{key}` and `{slug}`; a repository that sets nothing
//! gets `heph/{key}-{slug}`; a template or a key that would not make a branch is refused before
//! the agent runs; a revision stays on the branch its pull request has.

mod common;

use std::fmt::Write as _;

use common::{IDENTITY, Rig, agent_script, git, manifest, rig, run_with_env, stand_in_gh};
use contracts::v1alpha1::finished::Outcome;
use serde_json::{Value, json};

const TITLE: &str = "Make the reset spec wait for hydration";

fn with_template(template: Option<&str>) -> String {
    let mut text = manifest(&[]);
    if let Some(template) = template {
        write!(text, "\n[branch]\ntemplate = {template:?}\n").expect("a string");
    }
    text
}

/// Run a delivering workload for this rig, after `edit` has changed the workload, and say how it
/// ended and which branch it pushed.
fn delivered(
    name: &str,
    manifest_text: &str,
    edit: impl FnOnce(&mut Value),
    script: &str,
) -> (common::Ran, Option<String>) {
    delivered_in(rig(name, manifest_text), edit, script)
}

fn delivered_in(
    rig: Rig,
    edit: impl FnOnce(&mut Value),
    script: &str,
) -> (common::Ran, Option<String>) {
    let mut workload = common::workload(&rig.commit);
    workload["ticket"]["title"] = json!(TITLE);
    edit(&mut workload);
    let gh = stand_in_gh(&rig.scratch, 0);
    let arguments = [
        "--agent-command".to_owned(),
        json!(["sh", "-c", script]).to_string(),
        "--gh".to_owned(),
        gh.display().to_string(),
        "--deliver".to_owned(),
    ];
    let refs: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let ran = run_with_env(rig.scratch, &workload, None, &refs, &IDENTITY);
    let branch = std::fs::read_to_string(ran.scratch.path("record.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|record| record["pushedBranch"]["branch"].as_str().map(str::to_owned))
        .or_else(|| {
            std::fs::read_to_string(ran.scratch.path("record.json"))
                .ok()
                .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                .and_then(|record| {
                    record["pullRequest"]["headBranch"]
                        .as_str()
                        .map(str::to_owned)
                })
        });
    (ran, branch)
}

fn outcome(ran: &common::Ran) -> Outcome {
    common::finished(&ran.events()).0
}

#[test]
fn a_manifest_with_no_template_gives_the_name_it_always_gave() {
    let (ran, branch) = delivered("bt-none", &with_template(None), |_| {}, &agent_script(""));

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    assert_eq!(
        branch.as_deref(),
        Some("heph/12-make-the-reset-spec-wait-for-hydration")
    );
}

#[test]
fn a_template_with_a_prefix_and_the_ticket_key_renders() {
    let (ran, branch) = delivered(
        "bt-prefix",
        &with_template(Some("feature/{key}-{slug}")),
        |w| w["ticket"]["key"] = json!("PROJ-12"),
        &agent_script(""),
    );

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    assert_eq!(
        branch.as_deref(),
        Some("feature/PROJ-12-make-the-reset-spec-wait-for-hydration")
    );
}

#[test]
fn the_key_is_the_number_where_the_ticket_has_no_text_key() {
    let (ran, branch) = delivered(
        "bt-number",
        &with_template(Some("team/{key}")),
        |_| {},
        &agent_script(""),
    );

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    assert_eq!(branch.as_deref(), Some("team/12"));
}

/// A marker the agent leaves at an absolute path that is not in its workspace, so that where the
/// agent runs from does not matter, and the means of knowing it ran: a control that must leave it.
fn marker_path(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("executor-bt-ran-{name}-{}", std::process::id()))
}

#[test]
fn the_marker_an_agent_leaves_is_seen_where_the_agent_did_run() {
    // The control for the tests below: with a template that is accepted, the same script leaves
    // its marker where the tests look for it, so an absent marker means the agent did not run.
    let marker = marker_path("control");
    let _ = std::fs::remove_file(&marker);
    let (ran, _) = delivered(
        "bt-control",
        &with_template(Some("feature/{key}")),
        |_| {},
        &format!("touch {}; {}", marker.display(), agent_script("")),
    );

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    assert!(
        marker.exists(),
        "the agent's marker is not where it is looked for"
    );
    let _ = std::fs::remove_file(&marker);
}

#[test]
fn a_template_without_the_key_is_refused_before_the_agent_runs() {
    let marker = marker_path("nokey");
    let _ = std::fs::remove_file(&marker);
    let (ran, branch) = delivered(
        "bt-nokey",
        &with_template(Some("feature/{slug}")),
        |_| {},
        &format!("touch {}; {}", marker.display(), agent_script("")),
    );

    assert_ne!(outcome(&ran), Outcome::Completed);
    assert!(branch.is_none());
    assert!(!marker.exists(), "the agent must not have run");
    let reason = common::finished(&ran.events()).1;
    assert!(
        reason.contains("manifest") && reason.contains("branch.template"),
        "{reason}"
    );
}

#[test]
fn a_template_that_renders_a_name_git_refuses_is_refused_before_the_agent_runs() {
    let (ran, branch) = delivered(
        "bt-badref",
        // Valid to the schema, but a name ending in `.lock` is not a branch.
        &with_template(Some("work/{key}.lock")),
        |_| {},
        &agent_script(""),
    );

    assert_ne!(outcome(&ran), Outcome::Completed);
    assert!(branch.is_none());
    let reason = common::finished(&ran.events()).1;
    assert!(reason.contains("work/12.lock"), "{reason}");
}

#[test]
fn a_key_with_a_space_or_dots_never_reaches_a_ref_and_the_agent_does_not_run() {
    for (index, key) in ["PROJ 12", "a..b", "-x", "PROJ/12", "a;b"]
        .into_iter()
        .enumerate()
    {
        let marker = marker_path(&format!("key-{index}"));
        let _ = std::fs::remove_file(&marker);
        let (ran, branch) = delivered(
            &format!("bt-key-{index}"),
            &with_template(Some("feature/{key}")),
            |w| w["ticket"]["key"] = json!(key),
            &format!("touch {}; {}", marker.display(), agent_script("")),
        );

        assert_ne!(outcome(&ran), Outcome::Completed, "{key:?}");
        assert!(branch.is_none(), "{key:?}");
        assert!(!marker.exists(), "{key:?}: the agent must not have run");
        let reason = common::finished(&ran.events()).1;
        assert!(reason.contains("key"), "{key:?}: {reason}");
    }
}

#[test]
fn a_ticket_started_again_has_its_restart_suffix_checked_with_the_rest_of_the_name() {
    // A name of 250 characters is a branch; with `-restart-12` added it is not one a file system
    // keeps, and the run is refused before the agent runs and not after its work.
    let template = format!("heph/{{key}}-{}", "a".repeat(247));
    let marker = marker_path("restart");
    let _ = std::fs::remove_file(&marker);
    let (ran, branch) = delivered(
        "bt-restart-long",
        &with_template(Some(&template)),
        |w| w["restart"] = json!(12),
        &format!("touch {}; {}", marker.display(), agent_script("")),
    );

    assert_ne!(outcome(&ran), Outcome::Completed, "{}", ran.stderr());
    assert!(branch.is_none());
    assert!(!marker.exists(), "the agent must not have run");
    let reason = common::finished(&ran.events()).1;
    assert!(reason.contains("-restart-12"), "{reason}");
}

#[test]
fn a_ticket_started_again_is_pushed_on_the_name_with_its_suffix() {
    let (ran, branch) = delivered(
        "bt-restart",
        &with_template(Some("feature/{key}")),
        |w| w["restart"] = json!(2),
        &agent_script(""),
    );

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    assert_eq!(branch.as_deref(), Some("feature/12-restart-2"));
}

#[test]
fn a_revision_stays_on_the_branch_its_pull_request_has_whatever_the_template_says() {
    let rig = rig("bt-revision", &with_template(Some("team/{key}-{slug}")));
    git(
        &rig.source,
        &["branch", "heph/12-an-earlier-title", &rig.commit],
    );

    let (ran, branch) = delivered_in(
        rig,
        |w| {
            w["revision"] = json!({
                "pullRequestNumber": "52",
                "pullRequestUrl": "https://github.com/erinversfeldcodes/gazebolang/pull/52",
                "branch": "heph/12-an-earlier-title",
                "attempt": 1,
                "failures": [{"name": "t", "result": "failure", "excerpt": "x"}]
            });
        },
        &agent_script(""),
    );

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    assert_eq!(branch.as_deref(), Some("heph/12-an-earlier-title"));
}

#[test]
fn a_template_the_agent_writes_into_the_workspace_is_not_read() {
    // The template is read before the agent starts. An agent that rewrites the manifest in its
    // workspace to name another branch changes nothing.
    let rewrite = "printf '[branch]\\ntemplate = \"stolen/{key}\"\\n' >> .athenaeum/manifest.toml;";
    let (ran, branch) = delivered(
        "bt-agent-edit",
        &with_template(Some("feature/{key}")),
        |_| {},
        &agent_script(rewrite),
    );

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    assert_eq!(branch.as_deref(), Some("feature/12"));
}
