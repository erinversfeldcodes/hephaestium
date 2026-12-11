//! A run records which agent session it was, and keeps the runtime's own store of it for as long
//! as the run's workspace is kept.

mod common;

use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;

use common::{Scratch, manifest, run_with_env, source, workload};
use contracts::v1alpha1::RunRecord;
use executor::adapter::Adapter;
use executor::claude_code::ClaudeCode;

const WITH_SESSION: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/claude-code/with-session.jsonl"
);
const WITHOUT_SESSION: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/claude-code/read-file.jsonl"
);
const SESSION: &str = "5f0c1b9e-2d4a-4c1e-9a77-3b8e6d2f1a40";

#[test]
fn claude_code_reports_its_session_in_its_init_and_in_its_result() {
    let init = r#"{"type":"system","subtype":"init","session_id":"abc-1","model":"m"}"#;
    let result = r#"{"type":"result","subtype":"success","session_id":"abc-1","result":"x"}"#;

    assert_eq!(ClaudeCode.session(init).as_deref(), Some("abc-1"));
    assert_eq!(ClaudeCode.session(result).as_deref(), Some("abc-1"));
}

#[test]
fn a_line_that_names_no_session_or_an_empty_one_gives_none() {
    for line in [
        r#"{"type":"system","subtype":"init","model":"m"}"#,
        r#"{"type":"system","subtype":"init","session_id":"","model":"m"}"#,
        r#"{"type":"assistant","message":{"content":[]}}"#,
        "not json at all session_id",
    ] {
        assert_eq!(ClaudeCode.session(line), None, "{line}");
    }
}

/// A `claude` that writes a transcript into the configuration directory it was given, as the
/// runtime does, and prints `recorded`.
fn stand_in(scratch: &Scratch, recorded: &str) -> PathBuf {
    let bin = scratch.path("bin");
    std::fs::create_dir_all(&bin).expect("a directory");
    let out = scratch.path("seen");
    std::fs::create_dir_all(&out).expect("a directory");
    let script = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > {out}/args.txt\ncat > /dev/null\nmkdir -p \"$CLAUDE_CONFIG_DIR/projects/-work\"\necho '{{\"type\":\"user\"}}' > \"$CLAUDE_CONFIG_DIR/projects/-work/{SESSION}.jsonl\"\ncat {recorded}\n",
        out = out.display(),
    );
    let claude = bin.join("claude");
    std::fs::write(&claude, script).expect("a script");
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    bin
}

struct Ran {
    record: RunRecord,
    scratch: Scratch,
    workload_id: String,
}

fn ran(name: &str, recorded: &str) -> Ran {
    let scratch = Scratch::new(name);
    let (_, commit) = source(&scratch, &manifest(&[]));
    let bin = stand_in(&scratch, recorded);
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").expect("a PATH")
    );
    let asked = workload(&commit);
    let workload_id = asked["id"].as_str().expect("an id").to_owned();
    let ran = run_with_env(
        scratch,
        &asked,
        None,
        &[],
        &[("PATH", &path), ("CLAUDE_CODE_OAUTH_TOKEN", "a-token")],
    );
    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    Ran {
        record: ran.record(),
        scratch: ran.scratch,
        workload_id,
    }
}

#[test]
fn a_stream_with_a_session_id_is_recorded_with_the_runtime() {
    let ran = ran("session-recorded", WITH_SESSION);

    let session = ran.record.agent_session.expect("a session");
    assert_eq!(session.runtime, "claude_code");
    assert_eq!(session.session_id, SESSION);
    assert_eq!(session.container, "", "the run was not contained");
}

#[test]
fn a_stream_with_no_session_id_records_the_runtime_and_no_id() {
    let ran = ran("session-none", WITHOUT_SESSION);

    let session = ran.record.agent_session.expect("a session");
    assert_eq!(session.runtime, "claude_code");
    assert_eq!(session.session_id, "", "never made up");
}

#[test]
fn the_store_the_session_was_written_to_is_beside_the_workspace_it_belongs_to() {
    let ran = ran("session-store", WITH_SESSION);

    let store = ran
        .scratch
        .path(&format!("work/{}.claude-config", ran.workload_id));
    assert!(
        store
            .join(format!("projects/-work/{SESSION}.jsonl"))
            .is_file(),
        "the transcript is in the run's configuration directory"
    );
    assert!(
        ran.scratch
            .path(&format!("work/{}", ran.workload_id))
            .is_dir(),
        "beside the workspace it belongs to"
    );
}

#[test]
fn the_agent_is_not_told_to_leave_no_session_behind() {
    let ran = ran("session-persisted", WITH_SESSION);

    let args = std::fs::read_to_string(ran.scratch.path("seen/args.txt")).expect("the arguments");
    assert!(
        !args.contains("--no-session-persistence"),
        "the transcript would not exist: {args}"
    );
}

#[test]
fn a_stand_in_agent_that_reports_no_session_is_recorded_with_none() {
    let scratch = Scratch::new("session-stand-in");
    let (_, commit) = source(&scratch, &manifest(&[]));
    let ran = common::run_with(
        scratch,
        &workload(&commit),
        Some(&common::transcript()),
        &[],
    );

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    let session = ran.record().agent_session.expect("a session");
    assert_eq!(session.session_id, "");
}
