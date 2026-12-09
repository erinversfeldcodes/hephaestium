//! The time a run has is its own: a second run in the same process is held to its own timeout,
//! not to the one the first run set. The executor binary runs one workload, but the library
//! does not, and a test or a long-lived caller runs several.

mod common;

use std::fmt::Write as _;

use common::{Rig, agent_script, manifest, rig, workload};
use contracts::v1alpha1::finished::Outcome;
use executor::secrets::Secrets;
use serde_json::{Value, json};

fn with_journey(journey: &str) -> String {
    let mut text = manifest(&[]);
    write!(
        text,
        "\n[stack]\nstart = [\"sh\", \"-c\", \"touch up\"]\nready = [\"sh\", \"-c\", \"test -f up\"]\nready_timeout_seconds = 5\nstop = [\"sh\", \"-c\", \"rm -f up\"]\ntimeout_seconds = 20\n\n[stack.journey]\nrun = [\"sh\", \"-c\", {journey:?}]\ntimeout_seconds = 20\nevidence = [\"evidence/**\"]\n"
    )
    .expect("a string");
    text
}

/// Run the executor in this process with `timeout` as the workload's own, and say how it ended.
fn in_process(rig: Rig, timeout: &str) -> (Outcome, String) {
    let Rig {
        scratch,
        commit,
        source,
    } = rig;
    let mut value: Value = workload(&commit);
    value["limits"]["timeout"] = json!(timeout);
    scratch.write("workload.json", &value.to_string());
    let script = agent_script("printf 'evidence/\\nup\\n' > .gitignore;");
    let args: Vec<String> = vec![
        "run".to_owned(),
        "--workload".to_owned(),
        scratch.path("workload.json").display().to_string(),
        "--work-dir".to_owned(),
        scratch.path("work").display().to_string(),
        "--record".to_owned(),
        scratch.path("record.json").display().to_string(),
        "--source".to_owned(),
        source.display().to_string(),
        "--agent-command".to_owned(),
        json!(["sh", "-c", script]).to_string(),
    ];
    let options = executor::cli::parse(args).expect("a command line");
    // SAFETY: no name is taken from the environment, so nothing is read or removed.
    let secrets = unsafe { Secrets::take(&[]) }.expect("no secrets");
    let mut out = Vec::new();
    executor::run::run(&options, "test", &secrets, &mut out).expect("the run is carried out");
    let events: Vec<contracts::v1alpha1::Event> = String::from_utf8(out)
        .expect("UTF-8")
        .lines()
        .map(|line| serde_json::from_str(line).expect("an event"))
        .collect();
    common::finished(&events)
}

#[test]
fn a_second_run_in_the_process_is_given_its_own_time_and_not_the_first_ones() {
    // The first run has two seconds; by the time the second begins they are long gone.
    let (first, reason) = in_process(rig("deadline-first", &with_journey("true")), "2s");
    assert_eq!(first, Outcome::Completed, "{reason}");
    std::thread::sleep(std::time::Duration::from_secs(3));

    let (second, reason) = in_process(rig("deadline-second", &with_journey("sleep 1")), "600s");

    assert_eq!(second, Outcome::Completed, "{reason}");
}
