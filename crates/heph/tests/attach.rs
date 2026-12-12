//! `heph attach WORKLOAD` drops a person into a run that is not live: a container of the run's own
//! image with the run's own limits, the run's workspace and session store mounted as they were,
//! and the runtime's own resume, with a terminal. These tests use a stand-in `docker` that records
//! how it was called, which shows what is asked for, and a run's directory made as a run leaves it.

mod common;

use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;
use std::process::{Command, Output};

use common::link::{Answer, Server};
use heph::link::{Client, Token};
use serde_json::{Value, json};

const ID: &str = "0b0e8f5e-5b8a-4c53-9a0e-3f1f2f0d9a11";
const SESSION: &str = "5c1d7a3e-session";
const DEVICE_TOKEN: &str = "hdt_the-device-token-0123456789";
const ROUTE: &str = "/worker/workloads/0b0e8f5e-5b8a-4c53-9a0e-3f1f2f0d9a11/interactive-sessions";

struct Rig {
    root: PathBuf,
}

impl Rig {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("heph-attach-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("bin")).expect("a directory");
        let rig = Self { root };
        rig.stand_in_docker();
        rig.a_run();
        rig
    }

    fn runs(&self) -> PathBuf {
        self.root.join("runs")
    }

    fn run(&self) -> PathBuf {
        self.runs().join(format!("owner-name/12-{ID}"))
    }

    fn work(&self) -> PathBuf {
        self.run().join("work")
    }

    fn store(&self) -> PathBuf {
        self.work().join(format!("{ID}.claude-config"))
    }

    fn calls(&self) -> PathBuf {
        self.root.join("docker-calls.log")
    }

    fn environment_seen(&self) -> PathBuf {
        self.root.join("docker-environment.log")
    }

    /// A `docker` that logs its arguments, one a field, and the environment it was started with,
    /// and ends as the file `docker-exit` says.
    fn stand_in_docker(&self) {
        let script = format!(
            "#!/bin/sh\nprintf '%s\\037' \"$@\" >> {calls}\nprintf '\\n' >> {calls}\nenv >> {environment}\nexit $(cat {exit} 2>/dev/null || echo 0)\n",
            calls = self.calls().display(),
            environment = self.environment_seen().display(),
            exit = self.root.join("docker-exit").display(),
        );
        let docker = self.root.join("bin/docker");
        std::fs::write(&docker, script).expect("a script");
        std::fs::set_permissions(&docker, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    }

    /// A run that ended blocked, as a worker leaves it: the record, the container it ran in, its
    /// workspace and the session store beside it, with the settings the agent was started with.
    fn a_run(&self) {
        let write = |path: PathBuf, text: String| {
            std::fs::create_dir_all(path.parent().expect("a parent")).expect("a directory");
            std::fs::write(path, text).expect("a file");
        };
        write(
            self.run().join("record.json"),
            json!({"outcome": "OUTCOME_BLOCKED", "agentSession": {
                "runtime": "claude_code", "sessionId": SESSION, "container": "heph-1-0"}})
            .to_string(),
        );
        write(
            self.run().join("workload.json"),
            json!({"id": ID}).to_string(),
        );
        write(
            self.run().join("container.json"),
            json!({"image": "an-image:1", "network": "heph-run", "proxy": "http://allowlist:3128", "openNetwork": false})
                .to_string(),
        );
        write(
            self.work().join(ID).join("src/main.rs"),
            "fn main() {}".to_owned(),
        );
        write(
            self.store().join("projects/-work/abc.jsonl"),
            "{}".to_owned(),
        );
        write(
            self.store().join("settings.json"),
            json!({"hooks": {"PreToolUse": [{"matcher": "Bash", "hooks": [{
                "type": "command",
                "command": "'/usr/local/bin/heph-hook' --deny 'Bash(pkill:*)'; s=$?; exit $s"}]}]},
                "permissions": {"deny": ["Bash(pkill:*)"]}})
            .to_string(),
        );
    }

    fn change(path: &std::path::Path, change: impl FnOnce(&mut Value)) {
        let mut value: Value =
            serde_json::from_str(&std::fs::read_to_string(path).expect("a file")).expect("json");
        change(&mut value);
        std::fs::write(path, value.to_string()).expect("a file");
    }

    fn change_run_file(&self, file: &str, change: impl FnOnce(&mut Value)) {
        Self::change(&self.run().join(file), change);
    }

    fn attach(&self, extra: &[&str]) -> Output {
        let path = format!(
            "{}:{}",
            self.root.join("bin").display(),
            std::env::var("PATH").expect("a PATH")
        );
        Command::new(env!("CARGO_BIN_EXE_heph"))
            .args(["attach", ID, "--runs-dir"])
            .arg(self.runs())
            .args(extra)
            .env("PATH", path)
            .env("HOME", &self.root)
            .env("USER", "erin")
            .env("CLAUDE_CODE_OAUTH_TOKEN", "claude-token-value")
            .env("HEPH_GITHUB_TOKEN", "github-write-token-value")
            .env("HEPH_WORKER_TOKEN", DEVICE_TOKEN)
            .env_remove("CLAUDE_CODE_OAUTH_TOKEN_FILE")
            .env_remove("XDG_CONFIG_HOME")
            .output()
            .expect("heph to run")
    }

    fn docker_calls(&self) -> Vec<Vec<String>> {
        std::fs::read_to_string(self.calls())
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

    fn records(&self) -> Vec<Value> {
        std::fs::read_to_string(self.run().join("interactive-sessions.jsonl"))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).expect("a record"))
            .collect()
    }

    /// That the run was refused with `why` in what was said, and no container was started.
    fn assert_refused(&self, output: &Output, why: &str) {
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "attached: {said}");
        assert!(said.contains(why), "expected `{why}` in: {said}");
        assert!(
            self.docker_calls().is_empty(),
            "a container was started: {:?}",
            self.docker_calls()
        );
        assert!(self.records().is_empty(), "a session was recorded");
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn after<'a>(call: &'a [String], flag: &str) -> &'a str {
    let at = call.iter().position(|word| word == flag).expect(flag);
    &call[at + 1]
}

#[test]
fn the_container_has_the_runs_own_flags_and_a_terminal_and_the_runtimes_own_resume() {
    let rig = Rig::new("flags");

    let output = rig.attach(&[]);

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let calls = rig.docker_calls();
    assert_eq!(calls.len(), 1, "{calls:?}");
    let call = &calls[0];
    let work = rig.work().display().to_string();
    let store = rig.store().display().to_string();
    let uid = rustix::process::getuid().as_raw();
    let gid = rustix::process::getgid().as_raw();
    let name = after(call, "--name").to_owned();
    assert!(name.contains(ID), "a name that finds the run: {name}");
    let expected: Vec<String> = [
        "run",
        "--rm",
        "--init",
        "--interactive",
        "--name",
        &name,
        "--tty",
        "--user",
        &format!("{uid}:{gid}"),
        "--cap-drop",
        "ALL",
        "--security-opt",
        "no-new-privileges",
        "--tmpfs",
        "/tmp:exec,size=1g",
        "--mount",
        &format!("type=bind,src={work},dst={work}"),
        "--workdir",
        &format!("{work}/{ID}"),
        "--network",
        "heph-run",
        "-e",
        "HTTP_PROXY=http://allowlist:3128",
        "-e",
        "HTTPS_PROXY=http://allowlist:3128",
        "-e",
        "http_proxy=http://allowlist:3128",
        "-e",
        "https_proxy=http://allowlist:3128",
        "-e",
        "NO_PROXY=localhost,127.0.0.1",
        "-e",
        "CLAUDE_CODE_OAUTH_TOKEN",
        "-e",
        "TMPDIR=/tmp",
        "-e",
        &format!("HOME={work}/.tool-home"),
        "an-image:1",
        "env",
        &format!("CLAUDE_CONFIG_DIR={store}"),
        "claude",
        "--resume",
        SESSION,
        "--settings",
        &format!("{store}/settings.json"),
        "--setting-sources",
        "user",
    ]
    .iter()
    .map(|word| (*word).to_owned())
    .collect();
    assert_eq!(call, &expected);
}

#[test]
fn no_credential_the_agent_did_not_have_reaches_the_container() {
    let rig = Rig::new("credentials");

    let output = rig.attach(&[]);

    assert!(output.status.success());
    let call = &rig.docker_calls()[0];
    let seen = std::fs::read_to_string(rig.environment_seen()).expect("an environment");
    for secret in ["github-write-token-value", "claude-token-value"] {
        assert!(
            !call.join(" ").contains(secret),
            "{secret} is in the command line"
        );
    }
    assert!(!seen.contains("HEPH_GITHUB_TOKEN"), "{seen}");
    assert!(!seen.contains("github-write-token-value"), "{seen}");
    assert!(
        seen.contains("CLAUDE_CODE_OAUTH_TOKEN=claude-token-value"),
        "the agent's own token is given, by name: {seen}"
    );
}

#[test]
fn what_the_person_did_is_recorded_in_the_runs_directory_as_a_persons() {
    let rig = Rig::new("record");

    let output = rig.attach(&["--github-login", "erinversfeldcodes"]);

    assert!(output.status.success());
    let records = rig.records();
    assert_eq!(records.len(), 2, "{records:?}");
    let (started, ended) = (&records[0], &records[1]);
    assert_eq!(started["event"], "started");
    assert_eq!(ended["event"], "ended");
    for record in &records {
        assert_eq!(record["user"], "erin");
        assert_eq!(record["githubLogin"], "erinversfeldcodes");
        assert_eq!(record["turnsBy"], "person");
        assert_eq!(record["sessionId"], SESSION);
        assert_eq!(record["runtime"], "claude_code");
        assert!(record["container"].as_str().expect("a name").contains(ID));
    }
    assert!(started["at"].as_str().expect("a time").ends_with('Z'));
    assert!(ended["at"].as_str().expect("a time").ends_with('Z'));
    assert_eq!(ended["exitCode"], 0);
    assert!(ended["seconds"].is_number());
    let own = std::fs::read_to_string(rig.run().join("record.json")).expect("a record");
    assert!(
        !own.contains("interactive"),
        "the run's own record is not rewritten: {own}"
    );
}

#[test]
fn a_session_that_ends_badly_is_recorded_with_how_it_ended() {
    let rig = Rig::new("exit");
    std::fs::write(rig.root.join("docker-exit"), "3").expect("a file");

    let output = rig.attach(&[]);

    assert_eq!(output.status.code(), Some(3));
    assert_eq!(rig.records()[1]["exitCode"], 3);
}

#[test]
fn a_live_run_is_refused() {
    let rig = Rig::new("live");
    let _held = heph::run_lock::hold(&rig.run()).expect("to hold the run");

    let output = rig.attach(&[]);

    rig.assert_refused(&output, "is live");
}

#[test]
fn a_run_with_no_record_is_refused() {
    let rig = Rig::new("no-record");
    std::fs::remove_file(rig.run().join("record.json")).expect("to remove");

    rig.assert_refused(&rig.attach(&[]), "has no record");
}

#[test]
fn a_run_whose_record_names_no_session_is_refused() {
    let rig = Rig::new("no-session");
    rig.change_run_file("record.json", |record| {
        record
            .as_object_mut()
            .expect("an object")
            .remove("agentSession");
    });
    rig.assert_refused(&rig.attach(&[]), "records no agent session");

    rig.change_run_file("record.json", |record| {
        record["agentSession"] = json!({"runtime": "claude_code", "sessionId": ""});
    });
    rig.assert_refused(&rig.attach(&[]), "records no agent session");
}

#[test]
fn a_runtime_that_is_not_supported_yet_is_refused() {
    for runtime in ["cortex_code", "pi"] {
        let rig = Rig::new(&format!("runtime-{runtime}"));
        rig.change_run_file("record.json", |record| {
            record["agentSession"]["runtime"] = json!(runtime);
        });

        rig.assert_refused(&rig.attach(&[]), &format!("{runtime} is not supported yet"));
    }
}

#[test]
fn a_workspace_that_was_removed_is_refused() {
    let rig = Rig::new("no-workspace");
    std::fs::remove_dir_all(rig.work().join(ID)).expect("to remove");

    rig.assert_refused(&rig.attach(&[]), "workspace was removed");
}

#[test]
fn a_session_store_that_is_missing_is_refused() {
    let rig = Rig::new("no-store");
    std::fs::remove_dir_all(rig.store()).expect("to remove");

    rig.assert_refused(&rig.attach(&[]), "session store is missing");
}

#[test]
fn a_run_with_no_recorded_container_is_refused() {
    let rig = Rig::new("no-container");
    std::fs::remove_file(rig.run().join("container.json")).expect("to remove");

    rig.assert_refused(&rig.attach(&[]), "records no container");
}

#[test]
fn a_run_whose_network_was_not_limited_is_not_given_one_by_attaching() {
    // A planted violation: a container with no network and no word that it is open.
    let rig = Rig::new("open-network");
    rig.change_run_file("container.json", |container| {
        let container = container.as_object_mut().expect("an object");
        container.remove("network");
        container.remove("proxy");
    });

    rig.assert_refused(&rig.attach(&[]), "network was not limited");
}

#[test]
fn settings_without_the_command_check_are_refused() {
    // A planted violation: the run's settings hold no hook.
    let rig = Rig::new("no-hook");
    Rig::change(&rig.store().join("settings.json"), |settings| {
        settings.as_object_mut().expect("an object").remove("hooks");
    });

    rig.assert_refused(&rig.attach(&[]), "no command check");
}

fn kept_ok() -> Server {
    Server::start(|_| Answer::Json(200, r#"{"kept":1}"#.to_owned()))
}

fn client(server: &Server) -> Client {
    Client::new(&server.address, Token::new(DEVICE_TOKEN.to_owned())).expect("a client")
}

/// The sittings a request reported.
fn reported(server: &Server) -> Vec<Value> {
    server
        .to(ROUTE)
        .iter()
        .flat_map(|request| {
            let body: Value = serde_json::from_str(&request.body).expect("a body");
            body["interactiveSessions"]
                .as_array()
                .cloned()
                .unwrap_or_default()
        })
        .collect()
}

#[test]
fn a_session_is_reported_to_the_control_plane_as_a_persons_with_who_when_and_how_long() {
    let rig = Rig::new("reported");
    let server = kept_ok();

    let output = rig.attach(&[
        "--github-login",
        "erinversfeldcodes",
        "--control-plane",
        &server.address,
    ]);

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let requests = server.to(ROUTE);
    assert_eq!(requests.len(), 1, "{:?}", server.requests());
    assert_eq!(
        requests[0].authorization.as_deref(),
        Some(format!("Bearer {DEVICE_TOKEN}").as_str())
    );
    let sessions = reported(&server);
    assert_eq!(sessions.len(), 1, "{sessions:?}");
    let session = &sessions[0];
    assert_eq!(session["osUser"], "erin");
    assert_eq!(session["githubLogin"], "erinversfeldcodes");
    assert_eq!(session["turnsBy"], "person");
    assert_eq!(session["exitCode"], 0);
    assert!(
        session["startedAt"]
            .as_str()
            .expect("a time")
            .ends_with('Z')
    );
    assert!(session["endedAt"].as_str().expect("a time").ends_with('Z'));
    assert!(
        session["seconds"].is_string(),
        "a 64-bit number is a string: {session}"
    );
    assert!(session["process"].as_u64().expect("a process") > 0);
}

#[test]
fn nothing_is_reported_where_no_control_plane_is_given_and_the_file_is_kept_for_later() {
    let rig = Rig::new("not-given");

    let output = rig.attach(&[]);

    assert!(output.status.success());
    assert_eq!(rig.records().len(), 2);
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(said.contains("not reported"), "{said}");
}

#[test]
fn a_session_the_control_plane_has_kept_is_not_sent_again_by_the_sweep() {
    let rig = Rig::new("once");
    let server = kept_ok();
    rig.attach(&["--control-plane", &server.address]);
    assert_eq!(reported(&server).len(), 1);

    let sent = heph::session_report::report_pending(&client(&server), &rig.runs());

    assert_eq!(sent, 0);
    assert_eq!(reported(&server).len(), 1, "a sitting was sent twice");
}

#[test]
fn a_control_plane_that_is_down_leaves_the_session_to_be_reported_by_the_sweep_once() {
    let rig = Rig::new("down");
    let down = Server::start(|_| Answer::Json(503, "{}".to_owned()));

    let output = rig.attach(&["--control-plane", &down.address]);

    assert!(
        output.status.success(),
        "attach itself does not fail for a report"
    );
    assert_eq!(rig.records().len(), 2, "the file is kept");
    let up = kept_ok();
    assert_eq!(
        heph::session_report::report_pending(&client(&up), &rig.runs()),
        1
    );
    assert_eq!(
        heph::session_report::report_pending(&client(&up), &rig.runs()),
        0
    );
    assert_eq!(reported(&up).len(), 1);
}

#[test]
fn a_token_or_a_transcript_in_the_file_is_not_sent() {
    // A planted violation: the file holds what a person typed and a token as the user.
    let rig = Rig::new("redaction");
    rig.attach(&[]);
    let lines: Vec<Value> = rig
        .records()
        .into_iter()
        .map(|mut line| {
            line["transcript"] = json!("please push with ghs_a-github-secret-aaaaaaaa");
            line["user"] = json!(DEVICE_TOKEN);
            line["githubLogin"] = json!("login with spaces and a ghs_secret");
            line
        })
        .collect();
    let text: Vec<String> = lines.iter().map(Value::to_string).collect();
    std::fs::write(
        rig.run().join("interactive-sessions.jsonl"),
        text.join("\n") + "\n",
    )
    .expect("a file");
    let server = kept_ok();

    let _ = heph::session_report::report_pending(&client(&server), &rig.runs());

    let traffic = String::from_utf8_lossy(&server.traffic()).into_owned();
    for planted in [
        "transcript",
        "please push",
        "ghs_",
        DEVICE_TOKEN.trim_start_matches("Bearer "),
    ] {
        assert!(
            !traffic
                .replace(&format!("Bearer {DEVICE_TOKEN}"), "")
                .contains(planted),
            "{planted} was sent: {traffic}"
        );
    }
    assert_eq!(reported(&server).len(), 1);
}

#[test]
fn the_device_token_never_reaches_the_container() {
    let rig = Rig::new("device-token");
    let server = kept_ok();

    rig.attach(&["--control-plane", &server.address]);

    let seen = std::fs::read_to_string(rig.environment_seen()).expect("an environment");
    assert!(!seen.contains(DEVICE_TOKEN), "{seen}");
    assert!(!rig.docker_calls()[0].join(" ").contains(DEVICE_TOKEN));
}
