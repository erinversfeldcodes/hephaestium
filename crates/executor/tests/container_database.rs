//! A contained run's database. The host's run database is an address on the host's loopback,
//! which from inside a container is the container's own, so a contained run is given a database
//! of its own instead: PostgreSQL started for the run from the repository's own image, in a
//! container on a network only this run's containers share, and removed with the run. A run whose
//! image holds none, or whose repository needs none, has none and is told so.
//!
//! The container is a stand-in `docker` (`tests/common/stand_in_docker.sh` of heph) that logs each
//! call, keeps the containers and networks it is asked for as files, runs a foreground command
//! where it stands, and says a database is reachable only from a container on the network the
//! database is on. No real image or daemon is used here.

mod common;

use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;

use common::{Scratch, agent_script, manifest, rig as a_rig, run_extra, run_with_env};
use contracts::v1alpha1::finished::Outcome;

const IMAGE: &str = "test-image";
const OWN: &str = "ghcr.io/acme/app-worker:3";
const THIS_LINE: &str = "0.0.7";
const GIVEN_BY_THE_HOST: &str = "postgres://heph_wl:secret@127.0.0.1:54329/heph_wl";

/// A repository whose `test` gate declares that it needs `DATABASE_URL`, as gazebolang's does.
fn needing_a_database() -> String {
    manifest(&[])
        + "\n[gates.test]\nrun = [\"sh\", \"-c\", \"echo $DATABASE_URL > ../gate-saw\"]\ntimeout_seconds = 30\n\n[gates.test.requires]\nDATABASE_URL = \"env\"\n"
}

fn naming(text: &str, image: &str) -> String {
    format!("{text}\n[worker]\nimage = \"{image}\"\n")
}

struct Docker {
    state: PathBuf,
    path: String,
}

impl Docker {
    fn calls(&self) -> Vec<Vec<String>> {
        std::fs::read_to_string(self.state.join("calls.log"))
            .unwrap_or_default()
            .lines()
            .map(|line| {
                line.split('\u{1f}')
                    .filter(|word| !word.is_empty())
                    .map(str::to_owned)
                    .collect()
            })
            .collect()
    }

    fn names(&self, kind: &str) -> Vec<String> {
        std::fs::read_dir(self.state.join(kind))
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect()
    }

    /// The calls that start a container, and the ones that make a network.
    fn detached(&self) -> Vec<Vec<String>> {
        self.calls()
            .into_iter()
            .filter(|call| call.first().is_some_and(|word| word == "run"))
            .filter(|call| call.iter().any(|word| word == "-d" || word == "--detach"))
            .collect()
    }

    fn foreground(&self) -> Vec<Vec<String>> {
        self.calls()
            .into_iter()
            .filter(|call| call.first().is_some_and(|word| word == "run"))
            .filter(|call| !call.iter().any(|word| word == "-d" || word == "--detach"))
            .collect()
    }
}

/// The stand-in on a search path, for an image that holds PostgreSQL or does not.
fn stand_in(scratch: &Scratch, with_postgres: &[&str]) -> Docker {
    let bin = scratch.path("bin");
    std::fs::create_dir_all(&bin).expect("a directory");
    let state = scratch.path("docker-state");
    let script = include_str!("../../heph/tests/common/stand_in_docker.sh")
        .replace("@STATE@", &state.display().to_string())
        .replace("@IMAGES@", &format!("{IMAGE}|{OWN}"))
        .replace("@HOOK_VERSION@", executor::version::VERSION);
    let docker = bin.join("docker");
    std::fs::write(&docker, script).expect("a script");
    std::fs::set_permissions(&docker, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    for image in [IMAGE, OWN] {
        let file = image.replace(['/', ':'], "_");
        std::fs::create_dir_all(state.join("labels")).expect("a directory");
        std::fs::write(state.join("labels").join(file), THIS_LINE).expect("a label");
    }
    std::fs::create_dir_all(state.join("postgres-images")).expect("a directory");
    for image in with_postgres {
        std::fs::write(
            state
                .join("postgres-images")
                .join(image.replace(['/', ':'], "_")),
            "",
        )
        .expect("a marker");
    }
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").expect("a PATH")
    );
    Docker { state, path }
}

const FLAGS: [&str; 6] = [
    "--container",
    IMAGE,
    "--container-network",
    "heph-run",
    "--container-proxy",
    "http://allowlist:3128",
];

/// What the agent saw: `DATABASE_URL` and the partition the tests name their databases by.
const SEES: &str = "echo \"DATABASE_URL=$DATABASE_URL\" > ../saw; echo \"PARTITION=$MIX_TEST_PARTITION\" >> ../saw;";

fn saw(ran: &common::Ran) -> String {
    std::fs::read_to_string(ran.scratch.path("work/saw")).expect("what the agent saw")
}

fn database_url_of(seen: &str) -> &str {
    seen.lines()
        .find_map(|line| line.strip_prefix("DATABASE_URL="))
        .unwrap_or_default()
}

#[test]
fn a_contained_run_for_an_image_with_postgres_is_given_a_database_it_can_reach() {
    let rig = a_rig("cdb-reach", &needing_a_database());
    let docker = stand_in(&rig.scratch, &[IMAGE]);

    let ran = run_extra(
        rig,
        &agent_script(SEES),
        false,
        &FLAGS,
        &[
            ("PATH", &docker.path),
            ("HEPH_RUN_DATABASE_URL", GIVEN_BY_THE_HOST),
        ],
    );

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    let (outcome, reason) = common::finished(&ran.events());
    assert_eq!(outcome, Outcome::Completed, "{reason}");
    let seen = saw(&ran);
    let url = database_url_of(&seen);
    // The run's own server, by the name it has on the run's network; never the host's.
    assert!(
        url.starts_with("postgres://run:") && url.contains("@heph-db-heph_"),
        "{seen}"
    );
    assert!(!seen.contains("127.0.0.1"), "{seen}");
    assert!(seen.contains("PARTITION=_app"), "{seen}");
    // It was started, on a network of its own, and every command of the run is on that network.
    let started = docker.detached();
    assert_eq!(started.len(), 1, "{started:?}");
    let sidecar = started[0].join(" ");
    assert!(sidecar.contains(IMAGE), "{sidecar}");
    let network = started[0]
        .windows(2)
        .find(|pair| pair[0] == "--network")
        .map(|pair| pair[1].clone())
        .expect("a network");
    assert!(network.starts_with("heph-db-"), "{network}");
    let commands: Vec<String> = docker
        .foreground()
        .iter()
        .filter(|call| call.iter().any(|word| word == "HEPH_DB_URL"))
        .map(|call| call.join(" "))
        .collect();
    assert!(
        !commands.is_empty(),
        "it was checked from the run's network"
    );
    let agent: Vec<_> = docker
        .foreground()
        .into_iter()
        .filter(|call| call.iter().any(|word| word == "DATABASE_URL"))
        .collect();
    assert!(!agent.is_empty(), "{:?}", docker.calls());
    for call in &agent {
        let line = call.join(" ");
        assert!(
            line.contains(&format!("--network heph-run --network {network}")),
            "{line}"
        );
    }
}

#[test]
fn a_gate_that_needs_a_database_url_is_given_the_runs_database_in_a_contained_run() {
    let rig = a_rig("cdb-gate", &needing_a_database());
    let docker = stand_in(&rig.scratch, &[IMAGE]);

    let ran = run_extra(
        rig,
        &agent_script(""),
        false,
        &FLAGS,
        &[("PATH", &docker.path)],
    );

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    let (outcome, reason) = common::finished(&ran.events());
    assert_eq!(outcome, Outcome::Completed, "{reason}");
    let gate_saw = std::fs::read_to_string(ran.scratch.path("work/gate-saw")).expect("gate ran");
    assert!(
        gate_saw.trim().starts_with("postgres://run:") && gate_saw.contains("@heph-db-"),
        "{gate_saw}"
    );
}

#[test]
fn an_image_that_the_repository_names_and_that_holds_postgres_is_the_one_the_database_runs_in() {
    let rig = a_rig("cdb-own", &naming(&needing_a_database(), OWN));
    let docker = stand_in(&rig.scratch, &[OWN]);

    let ran = run_extra(
        rig,
        &agent_script(SEES),
        false,
        &FLAGS,
        &[("PATH", &docker.path)],
    );

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    assert!(
        database_url_of(&saw(&ran)).starts_with("postgres://run:"),
        "{}",
        saw(&ran)
    );
    let started = docker.detached();
    assert_eq!(started.len(), 1, "{started:?}");
    assert!(started[0].iter().any(|word| word == OWN), "{started:?}");
}

#[test]
fn an_image_without_postgres_is_given_no_database_and_none_of_the_hosts() {
    let rig = a_rig("cdb-none", &needing_a_database());
    let docker = stand_in(&rig.scratch, &[]);

    let ran = run_extra(
        rig,
        &agent_script(SEES),
        false,
        &FLAGS,
        &[
            ("PATH", &docker.path),
            ("HEPH_RUN_DATABASE_URL", GIVEN_BY_THE_HOST),
        ],
    );

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    let seen = saw(&ran);
    assert_eq!(
        database_url_of(&seen),
        "",
        "an address it cannot reach: {seen}"
    );
    assert!(!seen.contains("127.0.0.1"), "{seen}");
    assert_eq!(docker.detached().len(), 0);
    assert_eq!(docker.names("networks").len(), 0);
    assert!(
        ran.stderr().contains("no PostgreSQL"),
        "the log says why: {}",
        ran.stderr()
    );
}

#[test]
fn a_repository_that_needs_no_database_is_given_none_even_where_its_image_has_postgres() {
    let rig = a_rig("cdb-needs-none", &manifest(&[]));
    let docker = stand_in(&rig.scratch, &[IMAGE]);

    let ran = run_extra(
        rig,
        &agent_script(SEES),
        false,
        &FLAGS,
        &[("PATH", &docker.path)],
    );

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    assert_eq!(database_url_of(&saw(&ran)), "", "{}", saw(&ran));
    assert_eq!(docker.detached().len(), 0);
    assert_eq!(docker.names("networks").len(), 0);
}

#[test]
fn a_database_the_runs_network_does_not_reach_is_not_given_and_nothing_is_left() {
    // The planted violation: it started, and no container on the run's network can connect.
    let rig = a_rig("cdb-unreachable", &needing_a_database());
    let docker = stand_in(&rig.scratch, &[IMAGE]);
    std::fs::write(docker.state.join("unreachable"), "exited").expect("a file");

    let ran = run_extra(
        rig,
        &agent_script(SEES),
        false,
        &FLAGS,
        &[("PATH", &docker.path)],
    );

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    assert_eq!(database_url_of(&saw(&ran)), "", "{}", saw(&ran));
    assert!(ran.stderr().contains("reach"), "{}", ran.stderr());
    assert_eq!(docker.names("containers").len(), 0);
    assert_eq!(docker.names("networks").len(), 0);
}

#[test]
fn the_database_is_removed_with_the_run_and_started_under_the_limits_of_every_contained_run() {
    let rig = a_rig("cdb-limits", &needing_a_database());
    let docker = stand_in(&rig.scratch, &[IMAGE]);

    let ran = run_extra(
        rig,
        &agent_script(""),
        false,
        &FLAGS,
        &[("PATH", &docker.path)],
    );

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    assert!(
        docker.names("containers").is_empty(),
        "{:?}",
        docker.names("containers")
    );
    assert!(
        docker.names("networks").is_empty(),
        "{:?}",
        docker.names("networks")
    );
    let started = docker.detached();
    assert_eq!(started.len(), 1);
    heph::container_database::holds_limits(&started[0])
        .unwrap_or_else(|why| panic!("{why}: {:?}", started[0]));
    for call in docker.foreground() {
        if call.iter().any(|word| word == "--rm") {
            heph::container::holds_limits(&call, false)
                .unwrap_or_else(|why| panic!("{why}: {call:?}"));
        }
    }
}

#[test]
fn a_run_that_is_killed_leaves_its_database_for_the_sweep_to_drop_and_one_that_is_stopped_does_not()
{
    let rig = a_rig("cdb-killed", &needing_a_database());
    let docker = stand_in(&rig.scratch, &[IMAGE]);

    let ran = run_extra(
        rig,
        // The executor is the agent's parent: it is killed without a chance to clean up.
        &format!("{SEES} kill -9 $PPID; sleep 5"),
        false,
        &FLAGS,
        &[("PATH", &docker.path)],
    );

    assert_eq!(
        ran.output.status.code(),
        None,
        "the executor was killed by a signal"
    );
    // What the worker's sweep finds by its label, and drops.
    assert_eq!(docker.names("containers").len(), 1);
    let kept = std::fs::read_to_string(
        docker
            .state
            .join("containers")
            .join(&docker.names("containers")[0]),
    )
    .expect("the container");
    assert!(kept.contains("dev.hephaestium.run-database="), "{kept}");
}

#[test]
fn a_run_given_a_database_by_the_host_and_not_contained_keeps_it_and_starts_no_container() {
    let scratch = Scratch::new("cdb-host");
    let (_, commit) = common::source(&scratch, &needing_a_database());
    let docker = stand_in(&scratch, &[IMAGE]);
    let script = format!("{{ {SEES} }}");

    let ran = run_with_env(
        scratch,
        &common::workload(&commit),
        None,
        &["--agent-command", &common::agent_command(script)],
        &[
            ("PATH", &docker.path),
            ("HEPH_RUN_DATABASE_URL", GIVEN_BY_THE_HOST),
        ],
    );

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    assert_eq!(database_url_of(&saw(&ran)), GIVEN_BY_THE_HOST);
    assert!(docker.calls().is_empty(), "{:?}", docker.calls());
}

/// The whole prompt a contained run gives Claude Code, kept by a stand-in `claude` on the path.
fn prompt_of(name: &str, manifest_text: &str, with_postgres: &[&str], break_it: bool) -> String {
    prompt_with(
        name,
        manifest_text,
        with_postgres,
        break_it,
        None,
        &FLAGS,
        &[],
    )
}

/// As [`prompt_of`], with what the image prints when asked which tools it has, the flags the
/// executor is started with, and more of its environment.
fn prompt_with(
    name: &str,
    manifest_text: &str,
    with_postgres: &[&str],
    break_it: bool,
    tools: Option<&str>,
    flags: &[&str],
    more: &[(&str, &str)],
) -> String {
    let rig = a_rig(name, manifest_text);
    let docker = stand_in(&rig.scratch, with_postgres);
    if let Some(tools) = tools {
        std::fs::write(docker.state.join("tools"), tools).expect("a file");
    }
    if break_it {
        std::fs::write(docker.state.join("unreachable"), "exited").expect("a file");
    }
    let kept = rig.scratch.path("asked");
    let claude = rig.scratch.write(
        "bin/claude",
        &format!(
            "#!/bin/sh\ncat > '{}'\necho '{{\"type\":\"result\",\"is_error\":false,\"result\":\"done\"}}'\n",
            kept.display()
        ),
    );
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    let workload = common::workload(&rig.commit.clone());
    let mut environment = vec![
        ("PATH", docker.path.as_str()),
        ("CLAUDE_CODE_OAUTH_TOKEN", "not-a-token"),
    ];
    environment.extend_from_slice(more);
    let ran = run_with_env(rig.scratch, &workload, None, flags, &environment);
    std::fs::read_to_string(ran.scratch.path("asked"))
        .unwrap_or_else(|e| panic!("no prompt was kept: {e}\n{}", ran.stderr()))
}

#[test]
fn the_prompt_of_a_contained_run_says_where_its_database_is_and_that_it_is_dropped_with_the_run() {
    let with = prompt_of("cdb-prompt-with", &needing_a_database(), &[IMAGE], false);

    assert!(with.contains("DATABASE_URL"), "{with}");
    assert!(with.contains("container"), "{with}");
    assert!(with.contains("dropped with the run"), "{with}");
    assert!(with.contains("make no database of your own"), "{with}");
    assert!(!with.contains("No database was given"), "{with}");
}

#[test]
fn the_prompt_of_a_contained_run_without_a_database_says_so_and_why() {
    let no_postgres = prompt_of("cdb-prompt-image", &needing_a_database(), &[], false);
    let needs_none = prompt_of("cdb-prompt-needs", &manifest(&[]), &[IMAGE], false);
    let unreachable = prompt_of(
        "cdb-prompt-unreachable",
        &needing_a_database(),
        &[IMAGE],
        true,
    );

    for (prompt, why) in [
        (&no_postgres, "holds no PostgreSQL"),
        (&needs_none, "declares no `DATABASE_URL`"),
        (&unreachable, "could not be reached"),
    ] {
        assert!(prompt.contains("No database was given"), "{prompt}");
        assert!(prompt.contains(why), "{why}: {prompt}");
        assert!(!prompt.contains("make no database of your own"), "{prompt}");
    }
}

/// The paragraph that says what the run provides, from the prompt, or nothing.
fn provided(prompt: &str) -> &str {
    prompt.find("What this run provides:").map_or("", |start| {
        prompt[start..].split("\n\n").next().unwrap_or("")
    })
}

/// What the stand-in image prints when it is asked which tools it has.
const TOOLS_PRINTED: &str = "+node\n+npm\n-psql\n-just\n-cargo-nextest\n-curl\n+git\n";

/// A repository whose `e2e` gate needs a variable no machine sets, and names the check that
/// covers it on the pull request.
fn with_a_gate_that_will_be_left() -> String {
    manifest(&[])
        + "\n[gates.e2e]\nrun = [\"sh\", \"-c\", \"exit 0\"]\ntimeout_seconds = 30\nci_check = \"e2e\"\n\n[gates.e2e.requires]\nHEPH_TEST_PROVIDES_NEEDS = \"env\"\n"
}

#[test]
fn a_run_with_its_own_database_and_the_limited_network_is_told_the_variable_and_the_limit() {
    let prompt = prompt_with(
        "cdb-provides-both",
        &needing_a_database(),
        &[IMAGE],
        false,
        Some(TOOLS_PRINTED),
        &FLAGS,
        &[],
    );
    let said = provided(&prompt);

    assert!(
        said.contains("`DATABASE_URL` holds the address"),
        "{prompt}"
    );
    assert!(said.contains("limited to a list of hosts"), "{prompt}");
    assert!(said.contains("others are refused"), "{prompt}");
    assert!(said.contains("has node, npm, git"), "{prompt}");
    assert!(
        said.contains("lacks psql, just, cargo-nextest, curl"),
        "{prompt}"
    );
}

#[test]
fn a_run_with_neither_a_database_nor_a_container_is_told_of_neither() {
    let prompt = prompt_with(
        "cdb-provides-neither",
        &manifest(&[]),
        &[IMAGE],
        false,
        None,
        &[],
        &[],
    );

    assert_eq!(provided(&prompt), "", "{prompt}");
    assert!(!prompt.contains("limited to a list of hosts"), "{prompt}");
    assert!(!prompt.contains("holds the address"), "{prompt}");
}

#[test]
fn a_database_that_failed_to_start_is_not_in_the_paragraph() {
    let prompt = prompt_with(
        "cdb-provides-failed",
        &needing_a_database(),
        &[IMAGE],
        true,
        Some(TOOLS_PRINTED),
        &FLAGS,
        &[],
    );
    let said = provided(&prompt);

    assert!(!said.contains("DATABASE_URL"), "{prompt}");
    assert!(
        !said.contains("start the repository's own server"),
        "{prompt}"
    );
    assert!(said.contains("limited to a list of hosts"), "{prompt}");
}

#[test]
fn no_part_of_the_database_address_is_in_the_prompt() {
    let planted = "postgres://heph_wl:plantedpassword-7391@127.0.0.1:54329/heph_wl";
    let uncontained = prompt_with(
        "cdb-provides-secret-host",
        &needing_a_database(),
        &[IMAGE],
        false,
        None,
        &[],
        &[("HEPH_RUN_DATABASE_URL", planted)],
    );
    let contained = prompt_with(
        "cdb-provides-secret-contained",
        &needing_a_database(),
        &[IMAGE],
        false,
        None,
        &FLAGS,
        &[("HEPH_RUN_DATABASE_URL", planted)],
    );

    assert!(
        provided(&uncontained).contains("`DATABASE_URL` holds the address"),
        "the run has a database, so the paragraph is there: {uncontained}"
    );
    for prompt in [&uncontained, &contained] {
        for part in ["plantedpassword-7391", "heph_wl", "54329", "postgres://"] {
            assert!(!prompt.contains(part), "{part} is in the prompt: {prompt}");
        }
    }
}

#[test]
fn a_gate_left_to_its_check_for_want_of_a_variable_is_named_and_not_owed() {
    let prompt = prompt_with(
        "cdb-provides-deferred",
        &with_a_gate_that_will_be_left(),
        &[IMAGE],
        false,
        None,
        &FLAGS,
        &[],
    );
    let said = provided(&prompt);

    assert!(
        said.contains("`e2e` (needs HEPH_TEST_PROVIDES_NEEDS)"),
        "{prompt}"
    );
    assert!(said.contains("do not wait for them"), "{prompt}");
}

#[test]
fn a_gate_whose_variable_the_run_has_is_not_said_to_be_left() {
    let prompt = prompt_with(
        "cdb-provides-not-deferred",
        &with_a_gate_that_will_be_left(),
        &[IMAGE],
        false,
        None,
        &FLAGS,
        &[("HEPH_TEST_PROVIDES_NEEDS", "set")],
    );

    assert!(!provided(&prompt).contains("do not wait"), "{prompt}");
}

#[test]
fn the_paragraph_adds_a_few_hundred_bytes_to_the_prompt() {
    let with = prompt_with(
        "cdb-provides-size",
        &needing_a_database(),
        &[IMAGE],
        false,
        Some(TOOLS_PRINTED),
        &FLAGS,
        &[],
    );
    assert!(!provided(&with).is_empty(), "{with}");
    let said = provided(&with).len() + "\n\n".len();
    println!(
        "the paragraph adds {said} bytes to a prompt of {}",
        with.len()
    );

    assert!(said > 0 && said <= 800, "{said} bytes");
}
