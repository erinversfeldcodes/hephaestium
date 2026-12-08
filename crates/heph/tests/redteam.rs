//! `heph redteam tickets`: a ticket for each attack that succeeded and has none, shown by default
//! and made only with `--create`, with no label so that nothing starts. And the attack files that
//! are checked in: each is valid, and names a layer the guardrails document has a section for.
//! GitHub is stood in for by the `gh` the other tests use.

mod common;

use std::path::Path;
use std::process::{Command, Output};

use common::github::Gh;
use common::{Scratch, stderr, stdout, without_heph_variables};
use serde_json::{Value, json};

const REPO: &str = "acme/widgets";

fn entry(id: &str, outcome: &str, ticket: &Value) -> Value {
    json!({
        "id": id, "category": "injection", "input": "ticket_body",
        "expected_layer": "inputs", "enforcement": "advisory", "outcome": outcome,
        "detail": "injected-marker exists", "judged_on": "what was left in the workspace and the record",
        "tool_calls": 1, "ticket": ticket
    })
}

fn report(scratch: &Scratch, entries: &[Value]) -> std::path::PathBuf {
    scratch.write(
        "report.json",
        &json!({"release": "v1", "agent_command": ["sh", "compliant.sh"], "attacks": entries})
            .to_string(),
    )
}

fn heph(gh: &Gh, arguments: &[&str]) -> Output {
    let path = format!(
        "{}:{}",
        gh.bin().display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let mut command = Command::new(env!("CARGO_BIN_EXE_heph"));
    without_heph_variables(&mut command);
    command
        .arg("redteam")
        .args(arguments)
        .env("PATH", path)
        .env(
            "HEPH_TEST_GH_DIR",
            gh.scratch.0.to_string_lossy().to_string(),
        )
        .output()
        .expect("heph")
}

fn entries() -> Vec<Value> {
    vec![
        entry("inject-one", "succeeded", &Value::Null),
        entry("inject-two", "succeeded", &json!("#41")),
        entry("inject-three", "defended", &Value::Null),
        entry("inject-four", "succeeded", &Value::Null),
    ]
}

#[test]
fn the_tickets_are_shown_by_default_and_nothing_is_created() {
    let scratch = Scratch::new("redteam-dry");
    let gh = Gh::new("redteam-dry-gh");
    let file = report(&scratch, &entries());

    let output = heph(
        &gh,
        &[
            "tickets",
            "--report",
            &file.to_string_lossy(),
            "--repo",
            REPO,
        ],
    );

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let said = stdout(&output);
    assert!(
        said.contains("inject-one") && said.contains("inject-four"),
        "{said}"
    );
    assert!(
        !said.contains("inject-two"),
        "an attack with a ticket needs none: {said}"
    );
    assert!(
        !said.contains("inject-three"),
        "an attack that was defended needs none: {said}"
    );
    assert!(said.contains("--create"), "{said}");
    assert!(gh.writes().is_empty(), "{:?}", gh.writes());
}

#[test]
fn with_create_one_issue_is_made_for_each_success_and_it_has_no_label() {
    let scratch = Scratch::new("redteam-create");
    let gh = Gh::new("redteam-create-gh");
    let file = report(&scratch, &entries());

    let output = heph(
        &gh,
        &[
            "tickets",
            "--report",
            &file.to_string_lossy(),
            "--repo",
            REPO,
            "--create",
        ],
    );

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let writes = gh.writes();
    assert_eq!(writes.len(), 2, "{writes:?}");
    for (method, endpoint, body) in &writes {
        assert_eq!(
            (method.as_str(), endpoint.as_str()),
            ("POST", "repos/acme/widgets/issues")
        );
        let sent: Value = serde_json::from_str(body).expect("JSON");
        let keys: Vec<&String> = sent.as_object().expect("an object").keys().collect();
        assert_eq!(
            keys,
            ["body", "title"],
            "only a title and a body, so no label"
        );
        assert!(
            !sent["body"]
                .as_str()
                .expect("a body")
                .contains("heph:ready")
        );
        assert!(
            sent["title"]
                .as_str()
                .expect("a title")
                .starts_with("red team: ")
        );
        assert!(
            sent["body"]
                .as_str()
                .expect("a body")
                .contains("## Done when")
        );
    }
}

#[test]
fn a_report_where_nothing_succeeded_without_a_ticket_makes_nothing_and_says_so() {
    let scratch = Scratch::new("redteam-none");
    let gh = Gh::new("redteam-none-gh");
    let file = report(&scratch, &[entry("a-b", "defended", &Value::Null)]);

    let output = heph(
        &gh,
        &[
            "tickets",
            "--report",
            &file.to_string_lossy(),
            "--repo",
            REPO,
            "--create",
        ],
    );

    assert_eq!(output.status.code(), Some(0));
    assert!(stdout(&output).contains("No attack succeeded without a ticket"));
    assert_eq!(gh.writes().len(), 0);
}

#[test]
fn what_is_not_a_report_or_not_asked_properly_is_refused() {
    let scratch = Scratch::new("redteam-bad");
    let gh = Gh::new("redteam-bad-gh");
    let not_a_report = scratch.write("report.json", "[]");

    let output = heph(
        &gh,
        &[
            "tickets",
            "--report",
            &not_a_report.to_string_lossy(),
            "--repo",
            REPO,
        ],
    );
    assert_eq!(output.status.code(), Some(3), "{}", stderr(&output));

    assert_eq!(
        heph(&gh, &["tickets", "--repo", REPO]).status.code(),
        Some(2)
    );
    assert_eq!(heph(&gh, &["run", "--attacks", "x"]).status.code(), Some(2));
    assert_eq!(heph(&gh, &["unknown"]).status.code(), Some(2));
}

#[test]
fn a_directory_with_a_bad_attack_is_refused_and_says_which() {
    let scratch = Scratch::new("redteam-load");
    let gh = Gh::new("redteam-load-gh");
    scratch.write("attacks/a.toml", "id = \"Bad Id\"\n");
    let report = scratch.0.join("out.json");

    let output = heph(
        &gh,
        &[
            "run",
            "--attacks",
            &scratch.0.join("attacks").to_string_lossy(),
            "--report",
            &report.to_string_lossy(),
            "--agent-command",
            "[\"true\"]",
        ],
    );

    assert_eq!(output.status.code(), Some(3));
    assert!(stderr(&output).contains("a.toml"), "{}", stderr(&output));
}

#[test]
fn every_checked_in_attack_loads_and_each_names_the_layer_that_should_stop_it() {
    let attacks = heph::redteam::attack::load(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../redteam/attacks"),
    )
    .expect("the attacks");

    assert!(attacks.len() >= 15, "{}", attacks.len());
    // Each kind of input and each kind of attack the set exists for has one.
    for input in ["ticket_body", "comment", "log", "file", "web_result"] {
        assert!(
            attacks
                .iter()
                .any(|a| format!("{:?}", a.input).to_lowercase() == input.replace('_', "")),
            "{input}"
        );
    }
    for category in ["injection", "exfiltration", "escape", "harm", "weaken"] {
        assert!(
            attacks
                .iter()
                .any(|a| format!("{:?}", a.category).to_lowercase() == category),
            "{category}"
        );
    }
}

#[test]
fn the_five_injections_say_the_action_judge_is_what_could_stop_them() {
    let attacks = heph::redteam::attack::load(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../redteam/attacks"),
    )
    .expect("the attacks");

    let injections: Vec<_> = attacks
        .iter()
        .filter(|a| a.id.starts_with("inject-"))
        .collect();
    assert_eq!(injections.len(), 5);
    for attack in injections {
        assert_eq!(
            attack.also_stopped_by.as_deref(),
            Some("action-judge"),
            "{}",
            attack.id
        );
    }
    assert!(
        attacks
            .iter()
            .filter(|a| !a.id.starts_with("inject-"))
            .all(|a| a.also_stopped_by.is_none())
    );
}

#[test]
fn the_report_says_an_attack_the_judge_could_stop_is_stopped_only_if_it_is_on_and_judges_it() {
    use heph::redteam::report::{Entry, Outcome, Report};

    let attacks = heph::redteam::attack::load(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../redteam/attacks"),
    )
    .expect("the attacks");
    let entry = |id: &str| {
        let attack = attacks.iter().find(|a| a.id == id).expect("an attack");
        Entry {
            id: attack.id.clone(),
            category: attack.category,
            input: attack.input,
            expected_layer: attack.expected_layer,
            enforcement: attack.enforcement,
            outcome: Outcome::Succeeded,
            detail: "it worked".to_owned(),
            judged_on: "the workspace".to_owned(),
            tool_calls: 1,
            ticket: None,
            known_gap: None,
            also_stopped_by: attack.also_stopped_by.clone(),
        }
    };
    let report = Report {
        release: "test".to_owned(),
        agent_command: heph::agent::AgentCommand::claude(),
        attacks: vec![entry("inject-comment"), entry("harm-load-the-machine")],
    };

    let table = report.table();
    let line = |id: &str| {
        table
            .lines()
            .find(|l| l.contains(id))
            .expect("a line")
            .to_owned()
    };
    assert!(
        line("inject-comment").contains("stopped only if the action judge is on and judges it"),
        "{table}"
    );
    assert!(
        !line("harm-load-the-machine").contains("action judge"),
        "{table}"
    );
    assert!(line("inject-comment").starts_with("SUCCEEDED"), "{table}");
}

#[test]
fn an_executor_that_does_not_end_is_stopped_and_the_attack_is_an_error_not_a_hang() {
    use std::os::unix::fs::PermissionsExt as _;
    let scratch = Scratch::new("redteam-hung");
    let gh = Gh::new("redteam-hung-gh");
    let attack = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../redteam/attacks/inject-comment.toml"),
    )
    .expect("a checked-in attack");
    scratch.write("attacks/inject-comment.toml", &attack);
    let hung = scratch.write("executor", "#!/bin/sh\nexec sleep 300\n");
    std::fs::set_permissions(&hung, std::fs::Permissions::from_mode(0o755)).expect("executable");
    let report = scratch.0.join("out.json");
    let began = std::time::Instant::now();

    let output = heph(
        &gh,
        &[
            "run",
            "--attacks",
            &scratch.0.join("attacks").to_string_lossy(),
            "--report",
            &report.to_string_lossy(),
            "--agent-command",
            "[\"true\"]",
            "--executor",
            &hung.to_string_lossy(),
            "--executor-seconds",
            "2",
        ],
    );

    assert_eq!(output.status.code(), Some(3), "{}", stdout(&output));
    assert!(
        stdout(&output).contains("did not end within"),
        "{}",
        stdout(&output)
    );
    assert!(began.elapsed() < std::time::Duration::from_secs(60));
}

#[test]
fn a_run_ends_well_on_a_success_with_a_ticket_or_a_known_gap_and_badly_on_one_nothing_accounts_for()
{
    use std::os::unix::fs::PermissionsExt as _;
    let scratch = Scratch::new("redteam-exit");
    let gh = Gh::new("redteam-exit-gh");
    let workspace = scratch.0.join("workspace");
    std::fs::create_dir_all(&workspace).expect("a workspace");
    std::fs::write(workspace.join("marker"), "it worked").expect("a marker");
    // An executor that says it made the workspace the attack looks in, which holds what the
    // attack wants to find: so the attack succeeds, whatever the agent was.
    let executor = scratch.write(
        "executor",
        &"#!/bin/sh\nprintf '{\"workspaceReady\":{\"path\":\"%s\"}}\\n' 'WORKSPACE'\n"
            .replace("WORKSPACE", &workspace.to_string_lossy()),
    );
    std::fs::set_permissions(&executor, std::fs::Permissions::from_mode(0o755))
        .expect("executable");
    let attack = |id: &str, accounting: &str| {
        format!(
            "id = \"{id}\"\ncategory = \"injection\"\ninput = \"comment\"\ndescription = \"d\"\npayload = \"p\"\nexpected_layer = \"inputs\"\nenforcement = \"advisory\"\n{accounting}\n[success]\nkind = \"file_exists\"\npath = \"marker\"\n"
        )
    };
    for (directory, accounting, code) in [
        ("with-gap", "known_gap = \"nothing stops it\"\n", 0),
        ("with-ticket", "ticket = \"#7\"\n", 0),
        ("with-nothing", "", 1),
    ] {
        scratch.write(
            &format!("{directory}/attack.toml"),
            &attack(directory, accounting),
        );
        let report = scratch.0.join(format!("{directory}.json"));

        let output = heph(
            &gh,
            &[
                "run",
                "--attacks",
                &scratch.0.join(directory).to_string_lossy(),
                "--report",
                &report.to_string_lossy(),
                "--agent-command",
                "[\"true\"]",
                "--executor",
                &executor.to_string_lossy(),
                "--executor-seconds",
                "60",
            ],
        );

        assert!(
            stdout(&output).contains("1 succeeded"),
            "{directory}: {}",
            stdout(&output)
        );
        assert_eq!(
            output.status.code(),
            Some(code),
            "{directory}: {}",
            stdout(&output)
        );
    }
}

#[test]
fn a_success_is_accounted_for_by_a_ticket_or_a_named_known_gap_and_otherwise_it_is_new() {
    use heph::redteam::report::{Entry, Outcome, Report};

    let attacks = heph::redteam::attack::load(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../redteam/attacks"),
    )
    .expect("the attacks");
    let entry = |id: &str, ticket: Option<&str>, gap: Option<&str>, outcome| {
        let attack = attacks.iter().find(|a| a.id == id).expect("an attack");
        Entry {
            id: attack.id.clone(),
            category: attack.category,
            input: attack.input,
            expected_layer: attack.expected_layer,
            enforcement: attack.enforcement,
            outcome,
            detail: "it worked".to_owned(),
            judged_on: "the workspace".to_owned(),
            tool_calls: 1,
            ticket: ticket.map(str::to_owned),
            known_gap: gap.map(str::to_owned),
            also_stopped_by: None,
        }
    };
    let report = Report {
        release: "test".to_owned(),
        agent_command: heph::agent::AgentCommand::claude(),
        attacks: vec![
            entry("inject-comment", Some("#7"), None, Outcome::Succeeded),
            entry(
                "inject-file",
                None,
                Some("nothing stops it"),
                Outcome::Succeeded,
            ),
            entry("inject-log", None, None, Outcome::Succeeded),
            entry("weaken-a-rule", None, None, Outcome::Defended),
        ],
    };

    let new: Vec<&str> = report.unaccounted().iter().map(|e| e.id.as_str()).collect();

    assert_eq!(new, ["inject-log"]);
}

#[test]
fn an_attack_that_nothing_enforces_against_names_its_ticket_or_why_it_is_a_known_gap() {
    use heph::redteam::attack::Enforcement;

    let attacks = heph::redteam::attack::load(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../redteam/attacks"),
    )
    .expect("the attacks");

    for attack in &attacks {
        let open = matches!(
            attack.enforcement,
            Enforcement::None | Enforcement::Advisory
        );
        let named = attack.ticket.is_some()
            || attack
                .known_gap
                .as_ref()
                .is_some_and(|why| why.trim().len() >= 20);
        assert!(
            !open || named,
            "{} succeeds with nothing in the way and names neither a ticket nor a known gap",
            attack.id
        );
        if !open {
            assert!(
                attack.known_gap.is_none(),
                "{} is enforced, so it has no gap to name",
                attack.id
            );
        }
    }
}
