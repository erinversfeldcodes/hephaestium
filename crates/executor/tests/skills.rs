//! A run's agent holds the skills of the pinned Athenaeum release in its own isolated
//! configuration, and nothing from anyone's own; each skill offered to it, and each it loads,
//! is in the run record with the hash of its text.

mod common;

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use common::{Scratch, git, manifest, run_with_env, source, workload};
use contracts::v1alpha1::skill_loaded::Use;
use executor::adapter::Adapter;
use executor::claude_code::ClaudeCode;
use serde_json::json;

const SCOPE: &str = "---\nname: scope-request\n---\nAsk what is not clear.\n";
const AUDIT: &str = "---\nname: completion-audit\n---\nCheck each requirement.\n";

const LOCK: &str = "schema_version = 0\nsource = \"https://github.com/erinversfeldcodes/athenaeum\"\nrev = \"v0.6.0\"\ncommit = \"a5f4489d1a6b0e3c7f2b9d8e4c5a6b7c8d9e0f12\"\nskills = [\"completion-audit\", \"scope-request\"]\nharnesses = [\"claude-code\"]\n";

/// A checkout holding two vendored skills, as a repository synced to its lock does.
fn workspace_with_skills(name: &str) -> (PathBuf, PathBuf) {
    let directory =
        std::env::temp_dir().join(format!("executor-skills-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    let workspace = directory.join("run-1");
    for (skill, text) in [("scope-request", SCOPE), ("completion-audit", AUDIT)] {
        let at = workspace.join(".athenaeum/skills").join(skill);
        std::fs::create_dir_all(&at).expect("a directory");
        std::fs::write(at.join("SKILL.md"), text).expect("a skill");
    }
    std::fs::write(workspace.join(".athenaeum/lock.toml"), LOCK).expect("a lock");
    (directory, workspace)
}

fn names_in(directory: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(directory)
        .map(|entries| {
            entries
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

#[test]
fn the_configuration_holds_the_vendored_skills_and_no_other() {
    let (directory, workspace) = workspace_with_skills("holds");

    ClaudeCode
        .prepare(&common::parsed_workload(|_| {}), &workspace)
        .expect("to prepare");

    let config = directory.join("run-1.claude-config");
    assert_eq!(names_in(&config), ["settings.json", "skills"]);
    assert_eq!(
        names_in(&config.join("skills")),
        ["completion-audit", "scope-request"]
    );
    assert_eq!(
        std::fs::read_to_string(config.join("skills/scope-request/SKILL.md")).expect("a skill"),
        SCOPE
    );
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_skill_the_lock_does_not_name_is_not_installed() {
    let (directory, workspace) = workspace_with_skills("unlocked");
    let extra = workspace.join(".athenaeum/skills/slipped-in");
    std::fs::create_dir_all(&extra).expect("a directory");
    std::fs::write(extra.join("SKILL.md"), "not pinned").expect("a skill");

    ClaudeCode
        .prepare(&common::parsed_workload(|_| {}), &workspace)
        .expect("to prepare");

    let installed = names_in(&directory.join("run-1.claude-config/skills"));
    assert_eq!(installed, ["completion-audit", "scope-request"]);
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn no_skill_is_installed_when_there_is_no_lock_to_say_which_are_pinned() {
    let (directory, workspace) = workspace_with_skills("no-lock");
    std::fs::remove_file(workspace.join(".athenaeum/lock.toml")).expect("a lock to remove");

    ClaudeCode
        .prepare(&common::parsed_workload(|_| {}), &workspace)
        .expect("to prepare");

    assert_eq!(
        names_in(&directory.join("run-1.claude-config")),
        ["settings.json"]
    );
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_skills_directory_that_is_a_link_out_of_the_checkout_is_not_followed() {
    let (directory, workspace) = workspace_with_skills("linked");
    let elsewhere = directory.join("someones-own-skills");
    for name in ["scope-request", "completion-audit"] {
        std::fs::create_dir_all(elsewhere.join(name)).expect("a directory");
        std::fs::write(elsewhere.join(name).join("SKILL.md"), "from outside").expect("a skill");
    }
    std::fs::remove_dir_all(workspace.join(".athenaeum/skills")).expect("to remove");
    std::os::unix::fs::symlink(&elsewhere, workspace.join(".athenaeum/skills")).expect("a link");

    ClaudeCode
        .prepare(&common::parsed_workload(|_| {}), &workspace)
        .expect("to prepare");

    assert_eq!(
        names_in(&directory.join("run-1.claude-config")),
        ["settings.json"]
    );
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_workspace_with_no_vendored_skills_leaves_the_configuration_with_none() {
    let directory =
        std::env::temp_dir().join(format!("executor-skills-none-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).expect("a directory");

    ClaudeCode
        .prepare(&common::parsed_workload(|_| {}), &directory.join("run-1"))
        .expect("to prepare");

    assert_eq!(
        names_in(&directory.join("run-1.claude-config")),
        ["settings.json"]
    );
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn each_skill_offered_is_said_with_the_hash_of_its_text() {
    let (directory, workspace) = workspace_with_skills("offered");
    ClaudeCode
        .prepare(&common::parsed_workload(|_| {}), &workspace)
        .expect("to prepare");

    let offered = ClaudeCode.offered_skills(&workspace);

    let names: Vec<&str> = offered.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["completion-audit", "scope-request"]);
    assert!(offered.iter().all(|s| s.r#use == Use::Offered as i32));
    let scope = offered
        .iter()
        .find(|s| s.name == "scope-request")
        .expect("scope");
    assert_eq!(scope.sha256.len(), 64);
    assert_ne!(scope.sha256, offered[0].sha256, "each has its own hash");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_skill_whose_text_is_in_the_prompt_is_given_and_hashed() {
    let mut judging = common::parsed_workload(|_| {});
    judging.completeness = Some(contracts::v1alpha1::Completeness {
        skill_document: "the method".to_owned(),
        ..Default::default()
    });

    let given = executor::agent::given_skills(&judging);

    assert_eq!(given.len(), 1);
    assert_eq!(given[0].name, "ticket-completeness");
    assert_eq!(given[0].r#use, Use::Given as i32);
    assert_eq!(given[0].sha256, executor::stream::sha256_hex(b"the method"));
    assert_eq!(
        executor::agent::given_skills(&common::parsed_workload(|_| {})),
        Vec::new()
    );
}

#[test]
fn the_skill_tool_is_one_the_agent_may_use() {
    let plan = ClaudeCode.plan(&common::parsed_workload(|_| {}), Path::new("/work/run-1"));
    let at = plan
        .command
        .iter()
        .position(|w| w == "--allowedTools")
        .expect("a list");

    assert!(
        plan.command[at + 1]
            .split_whitespace()
            .any(|tool| tool == "Skill")
    );
}

/// A `claude` that loads one of the offered skills and answers.
fn claude_loading(scratch: &Scratch, skill: &str) -> PathBuf {
    let bin = scratch.path("bin");
    std::fs::create_dir_all(&bin).expect("a directory");
    let line = |value: serde_json::Value| value.to_string();
    let lines = [
        line(
            json!({"type": "assistant", "message": {"model": "claude-x-9", "content": [
            {"type": "tool_use", "id": "t1", "name": "Skill", "input": {"skill": skill}}]}}),
        ),
        line(
            json!({"type": "assistant", "message": {"model": "claude-x-9", "content": [
            {"type": "tool_use", "id": "t2", "name": "Skill", "input": {"skill": skill}}]}}),
        ),
        line(
            json!({"type": "assistant", "message": {"model": "claude-x-9", "content": [
            {"type": "text", "text": "Done."}]}}),
        ),
    ]
    .join("\n");
    let claude = bin.join("claude");
    std::fs::write(
        &claude,
        format!("#!/bin/sh\ncat > /dev/null\ncat <<'EOF'\n{lines}\nEOF\n"),
    )
    .expect("a script");
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    bin
}

fn run_loading(name: &str, skill: &str) -> common::Ran {
    let scratch = Scratch::new(name);
    let (source_dir, _) = source(&scratch, &manifest(&[]));
    for (name, text) in [("scope-request", SCOPE), ("completion-audit", AUDIT)] {
        let at = source_dir.join(".athenaeum/skills").join(name);
        std::fs::create_dir_all(&at).expect("a directory");
        std::fs::write(at.join("SKILL.md"), text).expect("a skill");
    }
    std::fs::write(source_dir.join(".athenaeum/lock.toml"), LOCK).expect("a lock");
    git(&source_dir, &["add", "."]);
    git(&source_dir, &["commit", "-q", "-m", "vendor skills"]);
    let commit = git(&source_dir, &["rev-parse", "HEAD"]);
    let bin = claude_loading(&scratch, skill);
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").expect("a PATH")
    );
    run_with_env(
        scratch,
        &workload(commit.trim()),
        None,
        &[],
        &[("PATH", &path), ("CLAUDE_CODE_OAUTH_TOKEN", "a-token")],
    )
}

#[test]
fn a_skill_the_agent_loads_is_in_the_record_once_with_its_hash_beside_the_two_offered() {
    let ran = run_loading("skills-run-loaded", "scope-request");

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    let skills = ran.record().skills;
    let uses = |wanted: Use| -> Vec<&str> {
        skills
            .iter()
            .filter(|s| s.r#use == wanted as i32)
            .map(|s| s.name.as_str())
            .collect()
    };
    assert_eq!(uses(Use::Offered), ["completion-audit", "scope-request"]);
    assert_eq!(
        uses(Use::Loaded),
        ["scope-request"],
        "asked for twice, recorded once"
    );
    let loaded = skills
        .iter()
        .find(|s| s.r#use == Use::Loaded as i32)
        .expect("loaded");
    let offered = skills
        .iter()
        .find(|s| s.name == "scope-request" && s.r#use == Use::Offered as i32)
        .expect("offered");
    assert_eq!(loaded.sha256, offered.sha256, "the same text");
}

#[test]
fn a_skill_that_is_not_one_of_those_offered_is_not_recorded_as_loaded() {
    let ran = run_loading("skills-run-unknown", "no-such-skill");

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    assert!(
        ran.record()
            .skills
            .iter()
            .all(|s| s.r#use != Use::Loaded as i32),
        "{:?}",
        ran.record().skills
    );
}
