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

#[test]
fn a_template_without_the_key_is_refused_before_the_agent_runs() {
    let marker = "ran-the-agent";
    let (ran, branch) = delivered(
        "bt-nokey",
        &with_template(Some("feature/{slug}")),
        |_| {},
        &format!("touch ../{marker}; {}", agent_script("")),
    );

    assert_ne!(outcome(&ran), Outcome::Completed);
    assert!(branch.is_none());
    assert!(
        !ran.scratch.path(marker).exists()
            && !ran.scratch.path(&format!("work/../{marker}")).exists(),
        "the agent must not have run"
    );
    assert!(
        ran.stderr().contains("manifest") || common::finished(&ran.events()).1.contains("manifest")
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
        let (ran, branch) = delivered(
            &format!("bt-key-{index}"),
            &with_template(Some("feature/{key}")),
            |w| w["ticket"]["key"] = json!(key),
            &agent_script(""),
        );

        assert_ne!(outcome(&ran), Outcome::Completed, "{key:?}");
        assert!(branch.is_none(), "{key:?}");
        let reason = common::finished(&ran.events()).1;
        assert!(reason.contains("key"), "{key:?}: {reason}");
    }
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
