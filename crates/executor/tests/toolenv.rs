//! What a workspace's tools are given: a home to keep packages in, and the test database the
//! runtime made for the run, if it made one. The executor makes and drops none.

mod common;

use std::path::PathBuf;

use common::{Ran, Scratch, manifest, run_with_env, source, workload};
use serde_json::{Value, json};

const GIVEN: &str = "postgres://heph_wl_aaa:secretpart@127.0.0.1:1/heph_wl_aaa";

/// Run a stub agent that writes the variables it was given to `seen`.
fn run_agent(
    name: &str,
    id: &str,
    database: Option<&str>,
    steps: &[(&[&str], Option<&str>, u64)],
) -> Ran {
    let scratch = Scratch::new(name);
    let (_, commit) = source(&scratch, &manifest(steps));
    let mut value: Value = workload(&commit);
    value["id"] = json!(id);
    let script = format!(
        "{{ echo HOME=$HOME; echo DATABASE_URL=$DATABASE_URL; echo MIX_TEST_PARTITION=$MIX_TEST_PARTITION; echo RUN=$HEPH_RUN_DATABASE_URL; echo GH_TOKEN=$GH_TOKEN; }} > ../seen-{id}"
    );
    let mut environment = Vec::new();
    if let Some(url) = database {
        environment.push(("HEPH_RUN_DATABASE_URL", url));
    }
    run_with_env(
        scratch,
        &value,
        None,
        &["--agent-command", &json!(["sh", "-c", script]).to_string()],
        &environment,
    )
}

fn seen(ran: &Ran, id: &str) -> String {
    std::fs::read_to_string(ran.scratch.path(&format!("work/seen-{id}")))
        .expect("what the agent saw")
}

#[test]
fn the_agent_is_given_a_home_and_the_database_the_runtime_made_for_it() {
    let ran = run_agent("toolenv-agent", "wl-aaa", Some(GIVEN), &[]);
    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    let seen = seen(&ran, "wl-aaa");

    let home = ran.scratch.path("work/.tool-home");
    assert!(seen.contains(&format!("HOME={}", home.display())), "{seen}");
    // The address is passed whole; the run record and events redact nothing of it, as it
    // reaches only a database that is dropped with the run.
    assert!(seen.contains(&format!("DATABASE_URL={GIVEN}\n")), "{seen}");
    // A project's tests make databases of their own beside the given one: named apart, so
    // that two runs on the one server never make the same one.
    assert!(seen.contains("MIX_TEST_PARTITION=_heph_wl_aaa\n"), "{seen}");
    assert!(
        !seen.contains("GH_TOKEN=ghp"),
        "no credential reaches the agent: {seen}"
    );
}

#[test]
fn a_run_with_no_database_is_given_none() {
    let ran = run_agent("toolenv-none", "wl-none", None, &[]);
    let seen = seen(&ran, "wl-none");
    assert!(seen.contains("DATABASE_URL=\n"), "{seen}");
    assert!(seen.contains("MIX_TEST_PARTITION=\n"), "{seen}");
}

#[test]
fn a_server_a_person_names_is_no_longer_used() {
    let scratch = Scratch::new("toolenv-server");
    let (_, commit) = source(&scratch, &manifest(&[]));
    let script = "echo DATABASE_URL=$DATABASE_URL > ../seen";
    let ran = run_with_env(
        scratch,
        &workload(&commit),
        None,
        &["--agent-command", &json!(["sh", "-c", script]).to_string()],
        &[("HEPH_TEST_DATABASE_SERVER", "postgres://me@db.invalid:5432")],
    );
    let seen = std::fs::read_to_string(ran.scratch.path("work/seen")).expect("seen");
    assert_eq!(seen, "DATABASE_URL=\n");
}

#[test]
fn bootstrap_steps_run_in_the_tools_home() {
    let steps: [(&[&str], Option<&str>, u64); 1] =
        [(&["sh", "-c", "echo $HOME > ../home-seen"], None, 30)];
    let ran = run_agent("toolenv-bootstrap", "wl-boot", None, &steps);
    let at = ran.scratch.path("work/home-seen");
    let home = std::fs::read_to_string(at).expect("a home");
    assert_eq!(
        PathBuf::from(home.trim()),
        ran.scratch.path("work/.tool-home")
    );
}

/// `mix`, `npm` and `npx` are found and run when the environment holds only what the agent is
/// given. A machine that has none of them proves nothing here, and says so.
#[test]
fn mix_npm_and_npx_run_inside_the_agents_environment() {
    let path = std::env::var("PATH").unwrap_or_default();
    let found = |program: &str| {
        std::env::split_paths(&path).any(|directory| directory.join(program).is_file())
    };
    if !["mix", "npm", "npx"].iter().all(|program| found(program)) {
        eprintln!("skipped: mix, npm and npx are not all installed on this machine");
        return;
    }
    let scratch = Scratch::new("toolenv-tools");
    let (_, commit) = source(&scratch, &manifest(&[]));
    let script = "mix --version > ../mix.out 2>&1; echo $? > ../mix.code; \
                  npm --version > ../npm.out 2>&1; echo $? > ../npm.code; \
                  npx --version > ../npx.out 2>&1; echo $? > ../npx.code";
    let ran = run_with_env(
        scratch,
        &workload(&commit),
        None,
        &[
            "--agent-command",
            &json!(["sh", "-c", script]).to_string(),
            "--agent-env",
            "PATH",
        ],
        &[],
    );
    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    for tool in ["mix", "npm", "npx"] {
        let code = std::fs::read_to_string(ran.scratch.path(&format!("work/{tool}.code")))
            .expect("an exit code");
        let said = std::fs::read_to_string(ran.scratch.path(&format!("work/{tool}.out")))
            .unwrap_or_default();
        assert_eq!(code.trim(), "0", "{tool} said: {said}");
    }
}
