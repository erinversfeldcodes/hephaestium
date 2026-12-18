//! `heph worker`: claiming workloads from a control plane, running the executor on them,
//! sending what it says, and stopping when told to.
//!
//! The control plane is stood in for by a small server that keeps every byte it is sent, and
//! the executor by a script that prints a recorded run, so this proves what the worker does and
//! not what either of them does. The worker was run against the real control plane by hand.

mod common;

use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::link::{Answer, Request, Server};
use common::{Scratch, alive, gone_within_a_moment};
use rustix::process::{Pid, Signal, kill_process};
use serde_json::{Value, json};

const TOKEN: &str = "hdt_the-device-token-0123456789";
const GITHUB_SECRET: &str = "ghs_a-github-secret-aaaaaaaa";
const CLAUDE_SECRET: &str = "sk-ant-a-model-key-bbbbbbbb";
const FIRST: &str = "0d7a1c3e-6f2b-4b8a-9a31-2f6c9e1d4b55";
const SECOND: &str = "7e1b2c3d-1111-4222-8333-444455556666";

fn workload(id: &str) -> Value {
    json!({
        "id": id,
        "ticket": {"number": "12", "title": "t", "body": "b", "url": "https://github.com/acme/widgets/issues/12"},
        "repository": {"owner": "acme", "name": "widgets", "baseBranch": "main", "baseCommit": "0123456789abcdef0123456789abcdef01234567"},
    })
}

/// The answer to a claim that gives a workload.
fn given(id: &str, next_sequence: u64, lease_seconds: u64) -> Answer {
    Answer::Json(
        200,
        json!({"workload": workload(id), "lease": {"seconds": lease_seconds}, "nextSequence": next_sequence})
            .to_string(),
    )
}

fn ok() -> Answer {
    Answer::Json(200, "{}".to_owned())
}

fn is_claim(request: &Request) -> bool {
    request.path == "/worker/claim"
}

fn events_of(request: &Request) -> Vec<Value> {
    let body: Value = serde_json::from_str(&request.body).expect("a JSON body");
    body["events"].as_array().expect("events").clone()
}

/// What the executor stand-in does.
enum Executor {
    /// Leaves a checkout with build output in it, and ends as it is told.
    LeavesACheckout(&'static str),
    /// Three events and a record that says it completed.
    Completes,
    /// Ends because the usage limit refused it, saying the limit resets at the given time.
    Limited(&'static str),
    /// One event, then nothing until it is stopped.
    Hangs,
    /// As `Hangs`, and says it was told to stop, by a file, when the signal that asks it to
    /// arrives: what shows it was stopped politely and not killed after the grace.
    HangsUntilTold,
    /// As `Hangs`, with the process that waits working in its run's directory, where a sweep
    /// for leftovers looks.
    HangsInItsRunDirectory,
    /// The first workload hangs as `Hangs` does; any other completes as `Completes` does.
    HangsFirstCompletesOthers,
    /// One event, then nothing until it is told to stop, and then it says it was cancelled.
    SaysItWasCancelled,
    /// Builds in its run's directory, then ends with the given outcome, as `OUTCOME_FAILED` is.
    BuildsThenEnds(&'static str),
    /// Ends failed, and says in its record which attempt it was told to continue, as the real
    /// executor does, and keeps the patch it was given.
    RecordsWhatItContinued,
}

/// What the stand-in executor does when the usage limit refuses its run. With no reset, the
/// runtime said there was a limit and not when it ends.
fn stopped_by_the_limit(resets_at: &str) -> String {
    let resets = if resets_at.is_empty() {
        String::new()
    } else {
        format!(r#","resetsAt":"{resets_at}""#)
    };
    format!(
        r#"ev 1 '"started":{{"executorVersion":"0.0.0"}}'
ev 2 '"finished":{{"outcome":"OUTCOME_LIMITED"{resets}}}'
record OUTCOME_LIMITED 2"#
    )
}

/// What the stand-in executor does to leave a checkout with build output and end as told.
fn leaves_a_checkout(outcome: &str) -> String {
    format!(
        r#"ev 1 '"started":{{"executorVersion":"0.0.0"}}'
run=$(dirname "$wl")
mkdir -p "$run/work/repo/target"
echo built > "$run/work/repo/target/object"
ev 2 '"finished":{{"outcome":"{outcome}"}}'
record {outcome} 2"#
    )
}

/// One test's own home, where the worker is run from and where its run directories are made.
struct Rig {
    home: Scratch,
    /// Where run directories are made: the home's own, unless another worker's is shared.
    runs: PathBuf,
    /// The Postgres binaries the worker is told of, for a test about the runs' databases.
    postgres: Option<PathBuf>,
}

impl Rig {
    fn new(name: &str) -> Self {
        let home = Scratch::new(&format!("worker-{name}"));
        let runs = home.0.join("runs");
        let rig = Self {
            home,
            runs,
            postgres: None,
        };
        std::fs::create_dir_all(rig.seen()).expect("a directory");
        rig
    }

    /// A rig with a home of its own that makes its run directories where `other` does, as a
    /// second worker on the same machine does.
    fn sharing_runs_with(name: &str, other: &Self) -> Self {
        let mut rig = Self::new(name);
        rig.runs.clone_from(&other.runs);
        rig
    }

    fn seen(&self) -> PathBuf {
        self.home.0.join("executor/seen")
    }

    fn pid(&self, id: &str) -> Option<String> {
        std::fs::read_to_string(self.seen().join(format!("pid-{id}")))
            .ok()
            .map(|text| text.trim().to_owned())
    }

    fn ran(&self) -> Vec<String> {
        let mut ids: Vec<String> = std::fs::read_dir(self.seen())
            .expect("a directory")
            .flatten()
            .filter_map(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .strip_prefix("pid-")
                    .map(str::to_owned)
            })
            .collect();
        ids.sort();
        ids
    }

    fn executor(&self, mode: &Executor) -> PathBuf {
        let events = r#"
ev() { printf '{"workloadId":"%s","sequence":"%s","time":"2026-11-22T10:00:0%sZ",%s}\n' "$id" "$1" "$1" "$2"; }
record() { printf '{"workloadId":"%s","outcome":"%s","eventCount":"%s"}' "$id" "$1" "$2" > "$rec"; }
"#;
        let building;
        let limited;
        let body = match mode {
            Executor::Limited(resets_at) => {
                limited = stopped_by_the_limit(resets_at);
                &limited
            }
            Executor::BuildsThenEnds(outcome) => {
                building = format!(
                    r#"ev 1 '"started":{{"executorVersion":"0.0.0"}}'
run=$(dirname "$wl")
mkdir -p "$run/work/repo/src" "$run/work/.tool-home"
echo source > "$run/work/repo/src/main.rs"
echo cache > "$run/work/.tool-home/cache"
for b in target _build deps node_modules; do mkdir -p "$run/work/repo/$b"; echo built > "$run/work/repo/$b/object"; done
[ "{outcome}" = OUTCOME_COMPLETED ] && chmod 500 "$run/work/repo"
ev 2 '"finished":{{"outcome":"{outcome}"}}'
record {outcome} 2"#
                );
                &building
            }
            Executor::LeavesACheckout(outcome) => {
                building = leaves_a_checkout(outcome);
                &building
            }
            Executor::RecordsWhatItContinued => {
                r#"ev 1 '"started":{"executorVersion":"0.0.0"}'
[ -n "$patch" ] && cp "$patch" "$d/patch-$id"
ev 2 '"finished":{"outcome":"OUTCOME_FAILED"}'
printf '{"workloadId":"%s","outcome":"OUTCOME_FAILED","eventCount":"2","continuedAttempt":"%s"}' "$id" "$cont" > "$rec""#
            }
            Executor::Completes => {
                r#"ev 1 '"started":{"executorVersion":"0.0.0"}'
ev 2 '"agentMessage":{"text":"working"}'
ev 3 '"finished":{"outcome":"OUTCOME_COMPLETED"}'
record OUTCOME_COMPLETED 3"#
            }
            Executor::Hangs => {
                r#"ev 1 '"started":{"executorVersion":"0.0.0"}'
exec sleep 300"#
            }
            Executor::HangsUntilTold => {
                r#"ev 1 '"started":{"executorVersion":"0.0.0"}'
trap 'echo told > "$d/told-$id"; exit 0' TERM
sleep 300 </dev/null >/dev/null 2>&1 &
wait $!"#
            }
            Executor::HangsInItsRunDirectory => {
                r#"ev 1 '"started":{"executorVersion":"0.0.0"}'
cd "$(dirname "$wl")"
exec sleep 300"#
            }
            Executor::HangsFirstCompletesOthers => {
                r#"if [ "$id" = 0d7a1c3e-6f2b-4b8a-9a31-2f6c9e1d4b55 ]; then
  ev 1 '"started":{"executorVersion":"0.0.0"}'
  exec sleep 300
fi
ev 1 '"started":{"executorVersion":"0.0.0"}'
ev 2 '"agentMessage":{"text":"working"}'
ev 3 '"finished":{"outcome":"OUTCOME_COMPLETED"}'
record OUTCOME_COMPLETED 3"#
            }
            Executor::SaysItWasCancelled => {
                r#"trap 'ev 2 "\"finished\":{\"outcome\":\"OUTCOME_CANCELLED\"}"; record OUTCOME_CANCELLED 2; kill $sleeper; exit 0' TERM
sleep 300 &
sleeper=$!
ev 1 '"started":{"executorVersion":"0.0.0"}'
wait"#
            }
        };
        let script = format!(
            r#"#!/bin/sh
d={seen}
wl=''; rec=''; prev=''; patch=''; cont=''
for a in "$@"; do
  [ "$prev" = --continue-patch ] && patch="$a"
  [ "$prev" = --continued-attempt ] && cont="$a"
  [ "$prev" = --workload ] && wl="$a"
  [ "$prev" = --record ] && rec="$a"
  prev="$a"
done
id=$(sed -n 's/^  "id": "\([^"]*\)".*/\1/p' "$wl" | head -1)
printf '%s\n' "$@" > "$d/args-$id"
env > "$d/env-$id"
cp "$wl" "$d/workload-$id"
{events}
echo "$$" > "$d/pid-$id"
{body}
"#,
            seen = self.seen().display()
        );
        let path = self.home.0.join("executor/executor");
        std::fs::write(&path, script).expect("a script");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        path
    }

    fn secret_file(&self) -> PathBuf {
        let path = self.home.write("config/claude-secret", CLAUDE_SECRET);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).expect("chmod");
        path
    }

    /// The worker, with a token and the executor's secrets in the places it looks, and its
    /// output kept in files.
    fn start(&self, address: &str, mode: &Executor) -> Worker {
        self.start_with(address, mode, &[])
    }

    /// As `start`, with more arguments to `heph worker`.
    fn start_with(&self, address: &str, mode: &Executor, extra_args: &[&str]) -> Worker {
        self.start_in(address, mode, extra_args, &[])
    }

    /// As `start_with`, with these variables set in the worker's environment.
    fn start_in(
        &self,
        address: &str,
        mode: &Executor,
        extra_args: &[&str],
        variables: &[(&str, &str)],
    ) -> Worker {
        let executor = self.executor(mode);
        let claude = self.secret_file();
        let out = self.home.0.join("worker.out");
        let err = self.home.0.join("worker.err");
        let child = {
            let mut command = Command::new(env!("CARGO_BIN_EXE_heph"));
            common::without_heph_variables(&mut command);
            command
        }
        .current_dir(&self.home.0)
        .args(["worker", "--control-plane", address, "--executor"])
        .arg(executor)
        .arg("--runs-dir")
        .arg(&self.runs)
        .args(extra_args)
        .env("HOME", &self.home.0)
        .env("XDG_CONFIG_HOME", self.home.0.join("config"))
        .env("HEPH_WORKER_TOKEN", TOKEN)
        .env_remove("HEPH_WORKER_TOKEN_FILE")
        .env("HEPH_GITHUB_TOKEN", GITHUB_SECRET)
        .env_remove("HEPH_GITHUB_TOKEN_FILE")
        .env_remove("CLAUDE_CODE_OAUTH_TOKEN")
        .envs(variables.iter().copied())
        .env("CLAUDE_CODE_OAUTH_TOKEN_FILE", claude)
        // Most tests here are not about databases, and a cluster for each would be slow:
        // a directory that holds no server means no run is given one.
        .env(
            "HEPH_POSTGRES_BIN",
            self.postgres
                .clone()
                .unwrap_or_else(|| "/nonexistent".into()),
        )
        .stdin(Stdio::null())
        .stdout(std::fs::File::create(&out).expect("a file"))
        .stderr(std::fs::File::create(&err).expect("a file"))
        .spawn()
        .expect("the heph binary to run");
        Worker { child, out, err }
    }
}

struct Worker {
    child: Child,
    out: PathBuf,
    err: PathBuf,
}

impl Worker {
    fn signal(&self, signal: Signal) {
        let pid = Pid::from_raw(i32::try_from(self.child.id()).expect("a pid")).expect("a pid");
        kill_process(pid, signal).expect("the signal to be sent");
    }

    /// Wait for the worker to end, for a while.
    fn ends(&mut self) -> std::process::ExitStatus {
        let until = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(status) = self.child.try_wait().expect("to wait") {
                return status;
            }
            assert!(Instant::now() < until, "the worker did not end");
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    /// Stop it as a person does, and say how it ended.
    fn stops(&mut self) -> std::process::ExitStatus {
        self.signal(Signal::TERM);
        self.ends()
    }

    fn output(&self) -> String {
        format!(
            "{}{}",
            std::fs::read_to_string(&self.out).unwrap_or_default(),
            std::fs::read_to_string(&self.err).unwrap_or_default()
        )
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A control plane that gives `id` once, to the first claim, and has none after.
fn gives_once(id: &'static str, next_sequence: u64) -> Server {
    let given_already = Arc::new(Mutex::new(false));
    Server::start(move |request| {
        if is_claim(request) {
            let mut done = given_already.lock().expect("a lock");
            if *done {
                return Answer::NoContent;
            }
            *done = true;
            return given(id, next_sequence, 120);
        }
        ok()
    })
}

fn sequences(server: &Server) -> Vec<String> {
    server
        .to(&format!("/worker/workloads/{FIRST}/events"))
        .iter()
        .flat_map(events_of)
        .map(|event| event["sequence"].as_str().expect("a sequence").to_owned())
        .collect()
}

#[test]
fn a_workload_is_claimed_run_and_its_events_and_record_sent_in_order() {
    let rig = Rig::new("flow");
    let server = gives_once(FIRST, 1);
    let mut worker = rig.start(&server.address, &Executor::Completes);

    server.wait_for("the record", |s| {
        !s.to(&format!("/worker/workloads/{FIRST}/record"))
            .is_empty()
    });
    assert_eq!(sequences(&server), ["1", "2", "3"], "gapless and in order");
    let record = &server.to(&format!("/worker/workloads/{FIRST}/record"))[0];
    let record: Value = serde_json::from_str(&record.body).expect("a record");
    assert_eq!(record["outcome"], "OUTCOME_COMPLETED");

    // The executor was given the workload the control plane gave, and asked to deliver.
    let given: Value = serde_json::from_str(
        &std::fs::read_to_string(rig.seen().join(format!("workload-{FIRST}"))).expect("a file"),
    )
    .expect("JSON");
    assert_eq!(given, workload(FIRST));
    let args = std::fs::read_to_string(rig.seen().join(format!("args-{FIRST}"))).expect("a file");
    assert!(args.lines().any(|a| a == "--deliver"), "{args}");

    // Every request is the worker's, with the token, and it goes on asking afterwards.
    for request in server.requests() {
        assert_eq!(
            request.authorization.as_deref(),
            Some(format!("Bearer {TOKEN}").as_str())
        );
    }
    server.wait_for("a claim after the run", |s| {
        s.to("/worker/claim").len() >= 2
    });
    assert!(worker.stops().success(), "{}", worker.output());
    assert_eq!(rig.ran(), [FIRST], "it ran once");
}

#[test]
fn no_secret_of_this_machine_is_on_the_wire_and_the_token_is_in_nothing_but_the_header() {
    let rig = Rig::new("secrets");
    let server = gives_once(FIRST, 1);
    let mut worker = rig.start(&server.address, &Executor::Completes);
    server.wait_for("the record", |s| {
        !s.to(&format!("/worker/workloads/{FIRST}/record"))
            .is_empty()
    });
    assert!(worker.stops().success(), "{}", worker.output());

    // The secrets were on this machine, and the executor had them.
    let env = std::fs::read_to_string(rig.seen().join(format!("env-{FIRST}"))).expect("a file");
    assert!(
        env.contains(GITHUB_SECRET),
        "the executor was not given the GitHub token"
    );
    assert!(env.contains("CLAUDE_CODE_OAUTH_TOKEN_FILE="), "{env}");
    // But not the token that speaks for this machine to the control plane.
    assert!(
        !env.contains(TOKEN) && !env.contains("HEPH_WORKER_TOKEN"),
        "{env}"
    );

    let traffic = String::from_utf8_lossy(&server.traffic()).into_owned();
    assert!(traffic.contains("/worker/claim"), "nothing was captured");
    for secret in [GITHUB_SECRET, CLAUDE_SECRET] {
        assert!(!traffic.contains(secret), "{secret} was sent");
    }
    // The token is the header, for it is what the control plane knows the request by, and
    // nowhere else.
    let header = format!("Bearer {TOKEN}");
    assert!(traffic.contains(&header), "no request carried the token");
    for request in server.requests() {
        assert!(
            !request.body.contains(TOKEN),
            "the token was in a body: {}",
            request.path
        );
        assert!(!request.path.contains(TOKEN));
    }
    assert_eq!(traffic.replace(&header, "").matches(TOKEN).count(), 0);

    for secret in [TOKEN, GITHUB_SECRET, CLAUDE_SECRET] {
        assert!(!worker.output().contains(secret), "{secret} was printed");
    }
}

#[test]
fn a_claim_with_nothing_is_asked_again_and_not_in_a_tight_loop() {
    let rig = Rig::new("empty");
    let claims = Arc::new(Mutex::new(0));
    let counted = Arc::clone(&claims);
    let server = Server::start(move |request| {
        if !is_claim(request) {
            return ok();
        }
        let mut count = counted.lock().expect("a lock");
        *count += 1;
        if *count <= 3 {
            Answer::NoContent
        } else {
            given(FIRST, 1, 120)
        }
    });
    let mut worker = rig.start(&server.address, &Executor::Completes);

    server.wait_for("the record", |s| {
        !s.to(&format!("/worker/workloads/{FIRST}/record"))
            .is_empty()
    });
    let asked: Vec<Instant> = server.to("/worker/claim").iter().map(|r| r.at).collect();
    assert!(asked.len() >= 4, "{}", asked.len());
    for pair in asked[..4].windows(2) {
        assert!(
            pair[1] - pair[0] >= Duration::from_millis(900),
            "an answer that came at once was asked again at once"
        );
    }
    assert!(worker.stops().success(), "{}", worker.output());
}

#[test]
fn a_claim_whose_answer_is_lost_runs_nothing_and_is_asked_again_after_a_wait() {
    let rig = Rig::new("lost-claim");
    let claims = Arc::new(Mutex::new(0));
    let counted = Arc::clone(&claims);
    let server = Server::start(move |request| {
        if !is_claim(request) {
            return ok();
        }
        let mut count = counted.lock().expect("a lock");
        *count += 1;
        match *count {
            // The control plane took the claim, and the answer never arrived.
            1 => Answer::Drop,
            2 => given(SECOND, 1, 120),
            _ => Answer::NoContent,
        }
    });
    let mut worker = rig.start(&server.address, &Executor::Completes);

    server.wait_for("the record", |s| {
        !s.to(&format!("/worker/workloads/{SECOND}/record"))
            .is_empty()
    });
    let asked: Vec<Instant> = server.to("/worker/claim").iter().map(|r| r.at).collect();
    assert!(
        asked[1] - asked[0] >= Duration::from_millis(450),
        "it came back at once, with no wait: {:?}",
        asked[1] - asked[0]
    );
    assert!(worker.stops().success(), "{}", worker.output());
    assert_eq!(
        rig.ran(),
        [SECOND],
        "only the workload it was given ran, and once"
    );
}

#[test]
fn events_whose_answer_is_lost_are_sent_again_unchanged_and_the_run_is_not_started_again() {
    let rig = Rig::new("lost-events");
    let dropped = Arc::new(Mutex::new(false));
    let claimed = Arc::new(Mutex::new(false));
    let server = Server::start(move |request| {
        if is_claim(request) {
            let mut claimed = claimed.lock().expect("a lock");
            if std::mem::replace(&mut *claimed, true) {
                return Answer::NoContent;
            }
            return given(FIRST, 1, 120);
        }
        if request.path.ends_with("/events")
            && !std::mem::replace(&mut *dropped.lock().expect("a lock"), true)
        {
            return Answer::Drop;
        }
        ok()
    });
    let mut worker = rig.start(&server.address, &Executor::Completes);

    server.wait_for("the record", |s| {
        !s.to(&format!("/worker/workloads/{FIRST}/record"))
            .is_empty()
    });
    // What was sent twice is the same, and what the control plane would keep has no gap.
    let mut kept = std::collections::BTreeMap::new();
    for event in server
        .to(&format!("/worker/workloads/{FIRST}/events"))
        .iter()
        .flat_map(events_of)
    {
        let sequence: u64 = event["sequence"]
            .as_str()
            .expect("a sequence")
            .parse()
            .expect("a number");
        if let Some(earlier) = kept.insert(sequence, event.clone()) {
            assert_eq!(earlier, event, "a different event at a kept number");
        }
    }
    assert_eq!(kept.keys().copied().collect::<Vec<_>>(), [1, 2, 3]);
    assert!(worker.stops().success(), "{}", worker.output());
    assert_eq!(rig.ran(), [FIRST]);
}

#[test]
fn a_workload_the_control_plane_takes_back_stops_its_executor_at_once_and_the_worker_goes_on() {
    let rig = Rig::new("taken-back");
    let claims = Arc::new(Mutex::new(0));
    let counted = Arc::clone(&claims);
    let server = Server::start(move |request| {
        if is_claim(request) {
            let mut count = counted.lock().expect("a lock");
            *count += 1;
            return match *count {
                1 => given(FIRST, 1, 120),
                2 => given(SECOND, 1, 120),
                _ => Answer::NoContent,
            };
        }
        // The lease lapsed: nothing about the first workload is taken any more.
        if request.path.contains(FIRST) {
            return Answer::Json(
                409,
                r#"{"error":"this token does not hold the workload"}"#.to_owned(),
            );
        }
        ok()
    });
    // The first workload's executor never ends by itself, and says when it was told to.
    let mut worker = rig.start(&server.address, &Executor::HangsUntilTold);

    server.wait_for("the first workload's events", |s| {
        !s.to(&format!("/worker/workloads/{FIRST}/events"))
            .is_empty()
    });
    let pid = {
        let until = Instant::now() + Duration::from_secs(60);
        loop {
            if let Some(pid) = rig.pid(FIRST) {
                break pid;
            }
            assert!(Instant::now() < until, "no executor");
            std::thread::sleep(Duration::from_millis(25));
        }
    };
    assert!(
        gone_within_a_moment(&pid),
        "the executor of a workload that was taken back went on"
    );
    assert!(
        rig.seen().join(format!("told-{FIRST}")).is_file(),
        "it was killed after the grace and not told to stop, which is what stopping at once is"
    );
    // The worker is not stuck on it: it asks again and runs what it is given.
    server.wait_for("the second workload", |s| {
        !s.to(&format!("/worker/workloads/{SECOND}/events"))
            .is_empty()
    });
    assert!(
        server
            .to(&format!("/worker/workloads/{FIRST}/record"))
            .is_empty(),
        "a record was sent for a workload that was taken back"
    );
    worker.stops();
}

#[test]
fn a_stop_during_a_run_stops_the_executor_gives_the_workload_back_and_exits() {
    let rig = Rig::new("stop");
    let server = gives_once(FIRST, 1);
    let mut worker = rig.start(&server.address, &Executor::SaysItWasCancelled);
    server.wait_for("the first event", |s| {
        !s.to(&format!("/worker/workloads/{FIRST}/events"))
            .is_empty()
    });
    // The executor has set up how it answers a stop.
    let until = Instant::now() + Duration::from_secs(60);
    while rig.pid(FIRST).is_none() {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(25));
    }
    let claims = server.to("/worker/claim").len();

    let status = worker.stops();

    assert!(status.success(), "{}", worker.output());
    let pid = rig.pid(FIRST).expect("a pid");
    assert!(!alive(&pid), "the executor outlived the worker");
    // What the executor said when it was stopped (that it was cancelled) is not sent, because
    // the control plane would end the workload for good on it. The workload is given back.
    assert_eq!(sequences(&server), ["1"], "the cancelled event was sent");
    assert!(
        server
            .to(&format!("/worker/workloads/{FIRST}/record"))
            .is_empty(),
        "the cancelled record was sent on an operator's stop"
    );
    assert_eq!(
        server
            .to(&format!("/worker/workloads/{FIRST}/release"))
            .len(),
        1,
        "the workload was not given back"
    );
    assert_eq!(
        server.to("/worker/claim").len(),
        claims,
        "it claimed again after the stop"
    );
}

#[test]
fn a_cancel_asked_through_the_lease_stops_the_executor_and_sends_how_it_ended() {
    let rig = Rig::new("cancel-asked");
    let given_already = Arc::new(Mutex::new(false));
    let server = Server::start(move |request| {
        if is_claim(request) {
            let mut done = given_already.lock().expect("a lock");
            if std::mem::replace(&mut *done, true) {
                return Answer::NoContent;
            }
            return given(FIRST, 1, 120);
        }
        if request.path.ends_with("/events") || request.path.ends_with("/heartbeat") {
            return Answer::Json(200, r#"{"cancel":true}"#.to_owned());
        }
        ok()
    });
    let mut worker = rig.start(&server.address, &Executor::SaysItWasCancelled);

    server.wait_for("the record", |s| {
        !s.to(&format!("/worker/workloads/{FIRST}/record"))
            .is_empty()
    });

    // Unlike an operator's stop, what the executor says is sent, so the workload ends cancelled.
    assert!(
        sequences(&server).len() >= 2,
        "the cancelled event was not sent: {:?}",
        sequences(&server)
    );
    assert!(
        server
            .to(&format!("/worker/workloads/{FIRST}/release"))
            .is_empty(),
        "the workload was given back instead of cancelled"
    );
    worker.stops();
}

#[test]
fn a_workload_put_back_goes_on_from_the_number_the_control_plane_gives() {
    let rig = Rig::new("next-sequence");
    let server = gives_once(FIRST, 5);
    let mut worker = rig.start(&server.address, &Executor::Completes);

    server.wait_for("the record", |s| {
        !s.to(&format!("/worker/workloads/{FIRST}/record"))
            .is_empty()
    });
    assert_eq!(sequences(&server), ["5", "6", "7"]);
    assert!(worker.stops().success(), "{}", worker.output());
}

#[test]
fn a_run_that_says_nothing_is_kept_alive_by_a_heartbeat_well_inside_its_lease() {
    let rig = Rig::new("heartbeat");
    let claimed = Arc::new(Mutex::new(false));
    let server = Server::start(move |request| {
        if is_claim(request) {
            let mut claimed = claimed.lock().expect("a lock");
            if std::mem::replace(&mut *claimed, true) {
                return Answer::NoContent;
            }
            return given(FIRST, 1, 20);
        }
        ok()
    });
    let mut worker = rig.start(&server.address, &Executor::Hangs);

    let route = format!("/worker/workloads/{FIRST}/heartbeat");
    server.wait_for("two heartbeats", |s| s.to(&route).len() >= 2);
    let beats: Vec<Instant> = server.to(&route).iter().map(|r| r.at).collect();
    assert!(
        beats[1] - beats[0] <= Duration::from_secs(20 / 2),
        "the beats are spaced well inside half of a twenty second lease, with room for a loaded machine: {:?}",
        beats[1] - beats[0]
    );
    worker.stops();
}

#[test]
fn a_token_the_control_plane_refuses_ends_the_worker_without_showing_it() {
    let rig = Rig::new("refused");
    let server = Server::start(|_| Answer::Json(401, r#"{"error":"not authorized"}"#.to_owned()));
    let mut worker = rig.start(&server.address, &Executor::Completes);

    let status = worker.ends();

    assert_eq!(status.code(), Some(3), "{}", worker.output());
    assert!(
        worker.output().contains("does not accept the device token"),
        "{}",
        worker.output()
    );
    assert!(!worker.output().contains(TOKEN));
}

#[test]
fn a_control_plane_that_cannot_be_reached_is_tried_again_and_not_given_up_on() {
    let rig = Rig::new("unreachable");
    // Nothing listens here.
    let free = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
    let address = format!("http://{}", free.local_addr().expect("an address"));
    drop(free);
    let mut worker = rig.start(&address, &Executor::Completes);
    waits_for_output(&worker, "trying again");

    assert!(
        worker.child.try_wait().expect("to wait").is_none(),
        "it gave up"
    );
    let status = worker.stops();
    assert!(status.success(), "{}", worker.output());
    assert!(
        worker.output().contains("trying again"),
        "{}",
        worker.output()
    );
    assert!(!worker.output().contains(TOKEN));
}

#[test]
fn what_cannot_be_used_is_refused_before_anything_is_claimed() {
    let rig = Rig::new("usage");
    let run = |args: &[&str], token: Option<&str>| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_heph"));
        common::without_heph_variables(&mut command);
        command
            .current_dir(&rig.home.0)
            .arg("worker")
            .args(args)
            .env("HOME", &rig.home.0)
            .env("XDG_CONFIG_HOME", rig.home.0.join("config"))
            .env_remove("HEPH_WORKER_TOKEN_FILE")
            .env("HEPH_GITHUB_TOKEN", GITHUB_SECRET);
        match token {
            Some(token) => command.env("HEPH_WORKER_TOKEN", token),
            None => command.env_remove("HEPH_WORKER_TOKEN"),
        };
        command.output().expect("heph to run")
    };

    let no_address = run(&[], Some(TOKEN));
    assert_eq!(no_address.status.code(), Some(2));

    let no_token = run(&["--control-plane", "https://control.example.com"], None);
    assert_eq!(no_token.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&no_token.stderr).contains("HEPH_WORKER_TOKEN"));

    let in_the_clear = run(
        &["--control-plane", "http://control.example.com"],
        Some(TOKEN),
    );
    assert_eq!(in_the_clear.status.code(), Some(3));
    let said = String::from_utf8_lossy(&in_the_clear.stderr).into_owned();
    assert!(said.contains("https"), "{said}");
    assert!(!said.contains(TOKEN));
}

/// A control plane that gives `FIRST` to the first claim and `SECOND` to the second, and has
/// none after.
fn gives_two() -> Server {
    let claims = Arc::new(Mutex::new(0));
    Server::start(move |request| {
        if is_claim(request) {
            let mut count = claims.lock().expect("a lock");
            *count += 1;
            return match *count {
                1 => given(FIRST, 1, 120),
                2 => given(SECOND, 1, 120),
                _ => Answer::NoContent,
            };
        }
        ok()
    })
}

/// Wait until the worker has said `text`, which is the positive sign that it got as far as
/// whatever a test then shows it did not do. A fixed sleep shows only that nothing happened in
/// that time, which on a loaded machine may be before the worker had done anything.
fn waits_for_output(worker: &Worker, text: &str) {
    let until = Instant::now() + Duration::from_secs(60);
    while !worker.output().contains(text) {
        assert!(
            Instant::now() < until,
            "the worker never said {text:?}: {}",
            worker.output()
        );
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn waits_for_pid(rig: &Rig, id: &str) -> String {
    let until = Instant::now() + Duration::from_secs(60);
    loop {
        if let Some(pid) = rig.pid(id) {
            return pid;
        }
        assert!(Instant::now() < until, "no executor for {id}");
        std::thread::sleep(Duration::from_millis(25));
    }
}

#[test]
fn two_workloads_run_at_once_on_one_worker_and_finish_independently() {
    let rig = Rig::new("two-at-once");
    let server = gives_two();
    let mut worker = rig.start_with(
        &server.address,
        &Executor::HangsFirstCompletesOthers,
        &["--workloads", "2"],
    );

    // The second finishes while the first is still running: neither waited for the other.
    server.wait_for("the second workload's record", |s| {
        !s.to(&format!("/worker/workloads/{SECOND}/record"))
            .is_empty()
    });
    let first = waits_for_pid(&rig, FIRST);
    assert!(
        alive(&first),
        "the first workload's executor ended with the second's"
    );
    assert!(
        server
            .to(&format!("/worker/workloads/{FIRST}/record"))
            .is_empty(),
        "the first workload was ended by the second finishing"
    );
    assert!(
        server
            .to(&format!("/worker/workloads/{FIRST}/release"))
            .is_empty(),
        "the first workload was given back when the second finished"
    );

    // Each has a workspace of its own.
    let directories: Vec<_> = std::fs::read_dir(rig.home.0.join("runs/acme-widgets"))
        .expect("a runs directory")
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        directories.iter().any(|d| d.ends_with(FIRST)),
        "{directories:?}"
    );
    assert!(
        directories.iter().any(|d| d.ends_with(SECOND)),
        "{directories:?}"
    );

    // Every claim says how many the worker may run at once.
    for claim in server.to("/worker/claim") {
        let body: Value = serde_json::from_str(&claim.body).expect("a JSON body");
        assert_eq!(body["slots"], 2);
    }
    // The finished slot goes on claiming while the other is still running.
    server.wait_for("a claim after the second finished", |s| {
        s.to("/worker/claim").len() >= 3
    });
    assert!(alive(&first));
    worker.stops();
}

#[test]
fn an_interrupt_gives_back_every_workload_the_worker_holds() {
    let rig = Rig::new("stop-both");
    let server = gives_two();
    let mut worker = rig.start_with(&server.address, &Executor::Hangs, &["--workloads", "2"]);
    server.wait_for("both workloads' events", |s| {
        !s.to(&format!("/worker/workloads/{FIRST}/events"))
            .is_empty()
            && !s
                .to(&format!("/worker/workloads/{SECOND}/events"))
                .is_empty()
    });
    let pids = [waits_for_pid(&rig, FIRST), waits_for_pid(&rig, SECOND)];
    assert!(
        pids.iter().all(|pid| alive(pid)),
        "both run before the stop"
    );

    let status = worker.stops();

    assert!(status.success(), "{}", worker.output());
    for (id, pid) in [FIRST, SECOND].iter().zip(&pids) {
        assert!(!alive(pid), "the executor of {id} outlived the worker");
        assert_eq!(
            server.to(&format!("/worker/workloads/{id}/release")).len(),
            1,
            "{id} was not given back"
        );
        assert!(
            server
                .to(&format!("/worker/workloads/{id}/record"))
                .is_empty()
        );
    }
}

#[test]
fn a_worker_runs_one_workload_at_a_time_unless_asked_for_more() {
    let rig = Rig::new("one-slot");
    let server = gives_two();
    let mut worker = rig.start(&server.address, &Executor::HangsFirstCompletesOthers);
    server.wait_for("the first workload", |s| {
        !s.to(&format!("/worker/workloads/{FIRST}/events"))
            .is_empty()
    });
    // The worker says it is running the first before it is stopped, and a stop ends every slot
    // it has before it returns, so a second slot that was going to claim has done so by then.
    // A fixed wait would show only that nothing was claimed in that time.
    waits_for_output(&worker, &format!("workload {FIRST}: running"));
    worker.stops();
    assert_eq!(
        server.to("/worker/claim").len(),
        1,
        "it claimed a second while busy"
    );
    let claim: Value = serde_json::from_str(&server.to("/worker/claim")[0].body).expect("JSON");
    assert_eq!(claim["slots"], 1);
}

#[test]
fn a_number_of_workloads_that_is_zero_or_above_the_ceiling_is_refused_before_anything_is_claimed() {
    let rig = Rig::new("slots-refused");
    let server = gives_two();
    for (number, said) in [
        ("0", "at least one"),
        ("65", "above the most"),
        ("many", "whole number"),
    ] {
        let mut worker = rig.start_with(
            &server.address,
            &Executor::Completes,
            &["--workloads", number],
        );
        let status = worker.ends();
        assert_eq!(status.code(), Some(3), "{number}: {}", worker.output());
        let output = worker.output();
        assert!(
            output.contains(said) && output.contains("--workloads"),
            "{number}: {output}"
        );
    }
    assert!(server.requests().is_empty(), "something was claimed");
}

#[test]
fn a_second_worker_on_the_same_runs_directory_does_not_stop_the_first_ones_live_run() {
    let first_rig = Rig::new("sweep-first");
    let first_server = gives_once(FIRST, 1);
    let mut first = first_rig.start(&first_server.address, &Executor::HangsInItsRunDirectory);
    let pid = waits_for_pid(&first_rig, FIRST);

    // A second worker, a process of its own, sweeps the same runs directory before each claim.
    let second_rig = Rig::sharing_runs_with("sweep-second", &first_rig);
    let second_server = Server::start(|request| {
        if is_claim(request) {
            Answer::NoContent
        } else {
            ok()
        }
    });
    let mut second = second_rig.start(&second_server.address, &Executor::Completes);
    second_server.wait_for("the second worker's claim, which follows its sweep", |s| {
        !s.to("/worker/claim").is_empty()
    });
    let live = alive(&pid);
    let said = second.output();
    second.stops();
    first.stops();

    assert!(
        live,
        "the second worker stopped the first one's live run: {said}"
    );
    assert!(
        !said.contains("stopping process"),
        "the second worker took the live run for a finished one: {said}"
    );
}

/// A run directory a worker left behind: its small files and a checkout, last written `days`
/// ago.
fn left_behind(rig: &Rig, ticket: u32, id: &str, days: u64) -> PathBuf {
    let run = rig.home.0.join(format!("runs/acme-widgets/{ticket}-{id}"));
    std::fs::create_dir_all(run.join("work/target")).expect("a checkout");
    std::fs::write(run.join("work/target/big"), vec![0_u8; 20_000]).expect("build output");
    let then = std::time::SystemTime::now() - Duration::from_secs(days * 86_400);
    for name in ["record.json", "executor.log", "workload.json"] {
        let file = std::fs::File::create(run.join(name)).expect("a file");
        file.set_modified(then).expect("an old time");
    }
    run
}

const OLD: &str = "aaaaaaaa-1111-4222-8333-444455556666";
const RECENT: &str = "bbbbbbbb-1111-4222-8333-444455556666";
const LEASED: &str = "cccccccc-1111-4222-8333-444455556666";
const OPEN_PULL_REQUEST: &str = "dddddddd-1111-4222-8333-444455556666";

/// A control plane that has nothing to give, and says that the given workloads are still
/// needed.
fn holds(held: &'static [&'static str]) -> Server {
    Server::start(move |request| {
        if is_claim(request) {
            return Answer::NoContent;
        }
        if request.path == "/worker/workloads/held" {
            return Answer::Json(200, json!({ "held": held }).to_string());
        }
        ok()
    })
}

#[test]
fn a_finished_run_older_than_the_retention_period_loses_its_workspace_and_keeps_its_record() {
    let rig = Rig::new("retention-old");
    let old = left_behind(&rig, 12, OLD, 10);
    let server = holds(&[]);
    let mut worker = rig.start(&server.address, &Executor::Completes);
    let until = Instant::now() + Duration::from_secs(60);
    while old.join("work").exists() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!old.join("work").exists(), "{}", worker.output());
    for kept in ["record.json", "executor.log", "workload.json"] {
        assert!(old.join(kept).is_file(), "{kept} was removed");
    }
    worker.stops();
    let output = worker.output();
    assert!(output.contains("removed 1 workspace"), "{output}");
    assert!(output.contains("freed"), "{output}");
}

#[test]
fn the_control_plane_is_told_how_many_workspaces_a_cleanup_removed_and_how_many_bytes_it_freed() {
    let rig = Rig::new("cleanup-told");
    let old = left_behind(&rig, 12, OLD, 10);
    let server = holds(&[]);
    let mut worker = rig.start(&server.address, &Executor::Completes);
    server.wait_for("the cleanup report", |s| {
        !s.to("/worker/cleanup").is_empty()
    });
    assert!(!old.join("work").exists(), "{}", worker.output());
    let told = &server.to("/worker/cleanup")[0];
    let told: Value = serde_json::from_str(&told.body).expect("a body");
    assert_eq!(told["removed"], 1, "{told}");
    assert!(
        told["freedBytes"].as_u64().is_some_and(|n| n >= 20_000),
        "{told}"
    );
    worker.stops();
}

#[test]
fn a_cleanup_that_removes_nothing_with_room_to_spare_is_not_reported() {
    let rig = Rig::new("cleanup-quiet");
    let server = holds(&[]);
    let mut worker = rig.start(&server.address, &Executor::Completes);
    // The clearing ran once the worker made its run directory; the first claim comes after it.
    server.wait_for("a claim", |s| !s.to("/worker/claim").is_empty());
    std::thread::sleep(Duration::from_millis(300));
    assert!(server.to("/worker/cleanup").is_empty());
    worker.stops();
}

#[test]
fn a_cleanup_that_frees_nothing_is_reported_while_the_disk_is_under_the_floor() {
    let rig = Rig::new("cleanup-nothing-under-floor");
    let server = holds(&[]);
    let mut worker = rig.start_with(
        &server.address,
        &Executor::Completes,
        &["--min-free-gb", "99999999"],
    );
    server.wait_for("the cleanup report", |s| {
        !s.to("/worker/cleanup").is_empty()
    });
    let told: Value = serde_json::from_str(&server.to("/worker/cleanup")[0].body).expect("a body");
    assert_eq!(told["removed"], 0, "{told}");
    assert_eq!(told["freedBytes"], 0, "{told}");
    worker.stops();
}

#[test]
fn a_control_plane_that_does_not_know_the_cleanup_report_does_not_stop_the_worker() {
    let rig = Rig::new("cleanup-older-control-plane");
    let old = left_behind(&rig, 12, OLD, 10);
    let server = Server::start(|request| {
        if is_claim(request) {
            return Answer::NoContent;
        }
        if request.path == "/worker/workloads/held" {
            return Answer::Json(200, json!({ "held": [] }).to_string());
        }
        if request.path == "/worker/cleanup" {
            return Answer::Json(404, "{}".to_owned());
        }
        ok()
    });
    let mut worker = rig.start(&server.address, &Executor::Completes);
    server.wait_for("the cleanup report", |s| {
        !s.to("/worker/cleanup").is_empty()
    });
    assert!(!old.join("work").exists(), "{}", worker.output());
    server.wait_for("a claim after it", |s| !s.to("/worker/claim").is_empty());
    worker.stops();
}

#[test]
fn a_run_inside_the_period_a_leased_run_and_a_run_with_an_open_pull_request_keep_their_workspaces()
{
    let rig = Rig::new("retention-kept");
    // Just written, so inside the hour a run is kept when nothing says.
    let recent = left_behind(&rig, 12, RECENT, 0);
    let leased = left_behind(&rig, 13, LEASED, 30);
    let open = left_behind(&rig, 14, OPEN_PULL_REQUEST, 30);
    let old = left_behind(&rig, 15, OLD, 30);
    let server = holds(&[LEASED, OPEN_PULL_REQUEST]);
    let mut worker = rig.start(&server.address, &Executor::Completes);
    let until = Instant::now() + Duration::from_secs(60);
    while old.join("work").exists() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(50));
    }
    // The control plane was asked, and the sweep has run to its end, as the old run's is gone.
    assert!(!old.join("work").exists(), "{}", worker.output());
    for kept in [&recent, &leased, &open] {
        assert!(kept.join("work/target/big").is_file(), "{}", kept.display());
    }
    worker.stops();
}

#[test]
fn nothing_is_removed_when_the_control_plane_cannot_say_what_it_holds() {
    let rig = Rig::new("retention-unknown");
    let old = left_behind(&rig, 12, OLD, 30);
    let server = Server::start(|request| {
        if is_claim(request) {
            return Answer::NoContent;
        }
        Answer::Json(500, "{}".to_owned())
    });
    let mut worker = rig.start(&server.address, &Executor::Completes);
    server.wait_for("the question", |s| {
        !s.to("/worker/workloads/held").is_empty()
    });
    waits_for_output(&worker, "none was removed");
    assert!(old.join("work/target/big").is_file());
    worker.stops();
}

#[test]
fn nothing_is_removed_when_the_held_answer_has_an_entry_that_is_not_an_id() {
    let rig = Rig::new("retention-malformed");
    let old = left_behind(&rig, 12, OLD, 30);
    let server = Server::start(|request| {
        if is_claim(request) {
            return Answer::NoContent;
        }
        if request.path == "/worker/workloads/held" {
            return Answer::Json(200, json!({ "held": [LEASED, 7] }).to_string());
        }
        ok()
    });
    let mut worker = rig.start(&server.address, &Executor::Completes);
    server.wait_for("the question", |s| {
        !s.to("/worker/workloads/held").is_empty()
    });
    waits_for_output(&worker, "none was removed");
    assert!(old.join("work/target/big").is_file());
    worker.stops();
}

#[test]
fn the_period_is_set_by_a_flag_and_a_bad_one_is_refused_before_anything_is_claimed() {
    let rig = Rig::new("retention-flag");
    // Two days old: a period of 24 hours removes it, and one of 96 keeps it.
    let run = left_behind(&rig, 12, OLD, 2);
    let older = left_behind(&rig, 13, RECENT, 10);
    let server = holds(&[]);
    let mut longer = rig.start_with(
        &server.address,
        &Executor::Completes,
        &["--keep-runs-hours", "96"],
    );
    // The older one going shows that the clearing ran.
    let until = Instant::now() + Duration::from_secs(60);
    while older.join("work").exists() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!older.join("work").exists(), "{}", longer.output());
    assert!(
        run.join("work").exists(),
        "96 hours keeps it: {}",
        longer.output()
    );
    longer.stops();
    let mut worker = rig.start_with(
        &server.address,
        &Executor::Completes,
        &["--keep-runs-hours", "24"],
    );
    let until = Instant::now() + Duration::from_secs(60);
    while run.join("work").exists() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!run.join("work").exists(), "{}", worker.output());
    worker.stops();

    let mut refused = rig.start_with(
        &server.address,
        &Executor::Completes,
        &["--keep-runs-hours", "soon"],
    );
    let status = refused.ends();
    assert_eq!(status.code(), Some(3), "{}", refused.output());
    assert!(
        refused.output().contains("--keep-runs-hours"),
        "{}",
        refused.output()
    );
}

#[test]
fn a_run_that_failed_timed_out_or_was_blocked_loses_its_build_output_and_keeps_the_rest() {
    for outcome in ["OUTCOME_FAILED", "OUTCOME_TIMED_OUT", "OUTCOME_BLOCKED"] {
        let rig = Rig::new(&format!("build-output-{}", outcome.to_lowercase()));
        let server = gives_once(FIRST, 1);
        let mut worker = rig.start(&server.address, &Executor::BuildsThenEnds(outcome));
        server.wait_for("the record", |s| {
            !s.to(&format!("/worker/workloads/{FIRST}/record"))
                .is_empty()
        });
        let run = rig.runs.join(format!("acme-widgets/12-{FIRST}"));
        // Waited for as a whole: they are removed one at a time, in no order this can know.
        let built = [
            "repo/target",
            "repo/_build",
            "repo/deps",
            "repo/node_modules",
            ".tool-home",
        ];
        let until = Instant::now() + Duration::from_secs(60);
        while built.iter().any(|b| run.join("work").join(b).exists()) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(
            run.join("work/repo/src/main.rs").is_file(),
            "{outcome}: source\n{}",
            worker.output()
        );
        for built in built {
            assert!(
                !run.join("work").join(built).exists(),
                "{outcome}: {built}\n{}",
                worker.output()
            );
        }
        for kept in ["record.json", "workload.json", "executor.log"] {
            assert!(run.join(kept).is_file(), "{outcome}: {kept}");
        }
        worker.stops();
    }
}

#[test]
fn a_run_that_completed_is_not_asked_to_discard_its_build_output() {
    // The checkout is made undeletable, so what a completed run does is left to be seen:
    // it tries to delete the checkout and says so, and never goes to discard the build
    // output, which would be a second complaint and would take what it could.
    let rig = Rig::new("build-output-completed");
    let server = gives_once(FIRST, 1);
    let mut worker = rig.start(
        &server.address,
        &Executor::BuildsThenEnds("OUTCOME_COMPLETED"),
    );
    server.wait_for("the record", |s| {
        !s.to(&format!("/worker/workloads/{FIRST}/record"))
            .is_empty()
    });
    let run = rig.runs.join(format!("acme-widgets/12-{FIRST}"));
    let until = Instant::now() + Duration::from_secs(60);
    while !worker.output().contains("could not delete the checkout") && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(50));
    }
    let output = worker.output();
    let stopped = worker.stops();
    std::fs::set_permissions(
        run.join("work/repo"),
        std::fs::Permissions::from_mode(0o700),
    )
    .expect("to restore");
    assert!(stopped.success(), "{output}");
    assert!(output.contains("could not delete the checkout"), "{output}");
    assert!(!output.contains("could not remove"), "{output}");
}

const EARLIER: &str = "12-0b0e8f5e-5b8a-4c53-9a0e-3f1f2f0d9a11";

/// A repository with one commit, and in `rig`'s runs directory a run of ticket 12 that ended
/// failed after a lens refused it, whose checkout holds a committed change. Returns the base
/// commit.
fn a_failed_attempt_on(rig: &Rig) -> String {
    let git = |directory: &std::path::Path, args: &[&str]| {
        let output = Command::new("git")
            .arg("-C")
            .arg(directory)
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .output()
            .expect("git");
        assert!(output.status.success(), "git {args:?}: {output:?}");
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    };
    let source = rig.home.0.join("source");
    rig.home.write("source/README.md", "base\n");
    git(&rig.home.0, &["init", "-q", source.to_str().expect("utf8")]);
    git(&source, &["add", "."]);
    git(&source, &["commit", "-q", "-m", "base"]);
    let base = git(&source, &["rev-parse", "HEAD"]);

    let earlier = rig.runs.join("acme-widgets").join(EARLIER);
    let checkout = earlier.join("work").join(&EARLIER[3..]);
    git(
        &rig.home.0,
        &[
            "clone",
            "-q",
            source.to_str().expect("utf8"),
            checkout.to_str().expect("utf8"),
        ],
    );
    std::fs::write(checkout.join("refused.txt"), "refused by a lens\n").expect("a file");
    git(&checkout, &["add", "."]);
    git(&checkout, &["commit", "-q", "-m", "refused by a lens"]);
    std::fs::write(
        earlier.join("record.json"),
        r#"{"outcome":"OUTCOME_FAILED"}"#,
    )
    .expect("a record");
    let mut earlier_workload = workload(&EARLIER[3..]);
    earlier_workload["repository"]["baseCommit"] = json!(base);
    std::fs::write(earlier.join("workload.json"), earlier_workload.to_string())
        .expect("a workload");
    base
}

/// A control plane that gives the retry once, on `base`, and takes what is sent after.
fn gives_a_retry_on(base: &str) -> Server {
    let given_already = Arc::new(Mutex::new(false));
    let base = base.to_owned();
    Server::start(move |request| {
        if is_claim(request) {
            let mut done = given_already.lock().expect("a lock");
            if *done {
                return Answer::NoContent;
            }
            *done = true;
            let mut retry = workload(FIRST);
            retry["repository"]["baseCommit"] = json!(base);
            return Answer::Json(
                200,
                json!({"workload": retry, "lease": {"seconds": 120}, "nextSequence": 1})
                    .to_string(),
            );
        }
        ok()
    })
}

fn the_record_sent(server: &Server) -> Value {
    server.wait_for("the record", |s| {
        !s.to(&format!("/worker/workloads/{FIRST}/record"))
            .is_empty()
    });
    let record = &server.to(&format!("/worker/workloads/{FIRST}/record"))[0];
    serde_json::from_str(&record.body).expect("a record")
}

#[test]
fn a_retry_on_the_worker_that_kept_the_failed_attempt_starts_from_its_change_and_its_record_names_it()
 {
    let rig = Rig::new("continues");
    let base = a_failed_attempt_on(&rig);
    let server = gives_a_retry_on(&base);
    let mut worker = rig.start(&server.address, &Executor::RecordsWhatItContinued);

    let record = the_record_sent(&server);
    assert_eq!(
        record["continuedAttempt"],
        EARLIER[3..],
        "{}",
        worker.output()
    );
    let patch = std::fs::read_to_string(rig.seen().join(format!("patch-{FIRST}")))
        .expect("the executor was given a patch");
    assert!(patch.contains("refused.txt"), "{patch}");
    worker.stops();
}

#[test]
fn a_retry_on_another_worker_starts_from_the_base_and_its_record_continues_nothing() {
    // The failed attempt is in one worker's runs directory; the retry is claimed by a worker
    // whose runs directory is its own.
    let earlier_worker = Rig::new("earlier-worker");
    let base = a_failed_attempt_on(&earlier_worker);
    let rig = Rig::new("this-worker");
    let server = gives_a_retry_on(&base);
    let mut worker = rig.start(&server.address, &Executor::RecordsWhatItContinued);

    let record = the_record_sent(&server);
    assert_eq!(record["continuedAttempt"], "", "{}", worker.output());
    assert!(!rig.seen().join(format!("patch-{FIRST}")).exists());
    assert!(
        worker.output().contains("no earlier change on this worker"),
        "{}",
        worker.output()
    );
    worker.stops();
}

#[test]
fn a_worker_whose_run_hit_the_usage_limit_claims_nothing_until_it_resets() {
    let rig = Rig::new("limited");
    let server = gives_two();
    let mut worker = rig.start(&server.address, &Executor::Limited("2100-01-01T00:00:00Z"));

    server.wait_for("the record", |s| {
        !s.to(&format!("/worker/workloads/{FIRST}/record"))
            .is_empty()
    });
    // What it said is sent as any run's is: the control plane queues the work again.
    assert_eq!(sequences(&server), ["1", "2"]);
    let claims = server.to("/worker/claim").len();
    // The worker says so when it reaches the point where it would have claimed and holds back.
    waits_for_output(&worker, "the usage limit still holds");

    assert_eq!(
        server.to("/worker/claim").len(),
        claims,
        "it claimed while the limit held: {}",
        worker.output()
    );
    assert!(
        worker.output().contains("2100-01-01"),
        "it says until when: {}",
        worker.output()
    );
    assert!(worker.stops().success(), "{}", worker.output());
}

#[test]
fn a_worker_claims_again_once_the_limit_has_reset() {
    let rig = Rig::new("limit-past");
    let server = gives_two();
    let mut worker = rig.start(&server.address, &Executor::Limited("2000-01-01T00:00:00Z"));

    server.wait_for("the second workload", |s| {
        !s.to(&format!("/worker/workloads/{SECOND}/record"))
            .is_empty()
    });
    assert!(worker.stops().success(), "{}", worker.output());
}

/// With the real Postgres server binaries, which must be installed: the cluster is made
/// beside the test's own run directories and nothing else is connected to.
#[test]
fn a_run_is_given_a_database_of_its_own_which_is_dropped_when_it_ends() {
    let bin = heph::run_database::find_bin(|name| std::env::var(name).ok())
        .expect("the Postgres server binaries are installed");
    let mut rig = Rig::new("database");
    rig.postgres = Some(bin.clone());
    let server = gives_once(FIRST, 1);
    let mut worker = rig.start(&server.address, &Executor::Completes);

    server.wait_for("the record", |s| {
        !s.to(&format!("/worker/workloads/{FIRST}/record"))
            .is_empty()
    });
    let given = std::fs::read_to_string(rig.seen().join(format!("env-{FIRST}"))).expect("env");
    let url = given
        .lines()
        .find_map(|line| line.strip_prefix("HEPH_RUN_DATABASE_URL="))
        .unwrap_or_else(|| panic!("no database given: {}", worker.output()));
    assert!(url.starts_with("postgres://heph_0d7a1c3e"), "{url}");
    assert!(worker.stops().success(), "{}", worker.output());

    // Beside the runs directory, with no server left running and nothing left in it.
    let state = rig.home.0.join("runs-postgres");
    assert!(
        !state.join("data").join("postmaster.pid").exists(),
        "the server was left running"
    );
    let cluster = heph::run_database::Server::start(&bin, &state).expect("the cluster");
    let left = cluster.runs().expect("the runs");
    cluster.stop().expect("stopped");
    assert_eq!(left, Vec::<String>::new(), "{}", worker.output());
}

/// A rig whose worker is given the real Postgres server binaries.
fn rig_with_postgres(name: &str) -> (Rig, PathBuf) {
    let bin = heph::run_database::find_bin(|name| std::env::var(name).ok())
        .expect("the Postgres server binaries are installed");
    let mut rig = Rig::new(name);
    rig.postgres = Some(bin.clone());
    (rig, bin)
}

/// The databases the runs of this rig still hold, and the cluster stopped again.
fn held_databases(rig: &Rig, bin: &std::path::Path) -> Vec<String> {
    let cluster = heph::run_database::Server::start(bin, &rig.home.0.join("runs-postgres"))
        .expect("the cluster");
    let left = cluster.runs().expect("the runs");
    cluster.stop().expect("stopped");
    left
}

#[test]
fn a_worker_stopped_in_the_middle_of_a_run_drops_the_runs_database() {
    let (rig, bin) = rig_with_postgres("database-stop");
    let server = gives_once(FIRST, 1);
    let mut worker = rig.start(&server.address, &Executor::Hangs);
    waits_for_pid(&rig, FIRST);

    assert!(worker.stops().success(), "{}", worker.output());

    assert_eq!(held_databases(&rig, &bin), Vec::<String>::new());
}

#[test]
fn a_worker_drops_at_start_the_database_a_killed_worker_left_behind() {
    let (rig, bin) = rig_with_postgres("database-stray");
    let server = gives_once(FIRST, 1);
    let mut killed = rig.start(&server.address, &Executor::Hangs);
    let executor = waits_for_pid(&rig, FIRST);
    killed.signal(Signal::KILL);
    killed.ends();
    // Its executor goes too, as it would with the machine.
    let _ = std::process::Command::new("kill")
        .args(["-9", &executor])
        .status();
    assert_eq!(held_databases(&rig, &bin).len(), 1, "it was left behind");

    let idle = holds(&[]);
    let mut worker = rig.start(&idle.address, &Executor::Completes);
    idle.wait_for("a claim", |s| !s.to("/worker/claim").is_empty());
    worker.stops();

    assert_eq!(
        held_databases(&rig, &bin),
        Vec::<String>::new(),
        "{}",
        worker.output()
    );
}

/// A stand-in `docker` on a search path, which keeps the containers and networks a contained run's
/// database is made of as files. Returns the search path and the directory it keeps them in.
fn docker_of_databases(rig: &Rig) -> (String, PathBuf) {
    let bin = rig.home.0.join("docker-bin");
    let state = rig.home.0.join("docker-state");
    std::fs::create_dir_all(&bin).expect("a directory");
    let script = include_str!("common/stand_in_docker.sh")
        .replace("@STATE@", &state.display().to_string())
        .replace("@IMAGES@", "test-image")
        .replace("@HOOK_VERSION@", "0.0.0");
    let docker = bin.join("docker");
    std::fs::write(&docker, script).expect("a script");
    std::fs::set_permissions(&docker, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    std::fs::create_dir_all(state.join("containers")).expect("a directory");
    std::fs::create_dir_all(state.join("networks")).expect("a directory");
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").expect("a PATH")
    );
    (path, state)
}

/// What a contained run's executor leaves when it is killed: its database's container and network,
/// labelled with the runs directory they belong to.
fn leave_a_database(state: &std::path::Path, name: &str, owner: &std::path::Path) {
    let labels = format!(" dev.hephaestium.run-database={}", owner.display());
    std::fs::write(
        state.join("containers").join(name),
        format!(" {name}\n{labels}\n"),
    )
    .expect("a container");
    std::fs::write(
        state.join("networks").join(name),
        format!("internal\n{labels}\n"),
    )
    .expect("a network");
}

#[test]
fn a_worker_drops_at_start_the_database_a_killed_contained_run_left_behind_and_no_other_workers() {
    let rig = Rig::new("contained-database-stray");
    let (path, state) = docker_of_databases(&rig);
    leave_a_database(&state, "heph-db-heph_dead", &rig.runs);
    leave_a_database(
        &state,
        "heph-db-heph_somebody_elses",
        std::path::Path::new("/another/runs"),
    );

    let idle = holds(&[]);
    let mut worker = rig.start_in(&idle.address, &Executor::Completes, &[], &[("PATH", &path)]);
    idle.wait_for("a claim", |s| !s.to("/worker/claim").is_empty());
    worker.stops();

    assert!(
        !state.join("containers/heph-db-heph_dead").exists(),
        "{}",
        worker.output()
    );
    assert!(!state.join("networks/heph-db-heph_dead").exists());
    assert!(
        state
            .join("containers/heph-db-heph_somebody_elses")
            .exists(),
        "another runs directory's database was touched"
    );
    assert!(
        worker.output().contains("removed heph-db-heph_dead"),
        "{}",
        worker.output()
    );
}

#[test]
fn a_worker_drops_the_contained_database_of_a_run_whose_executor_ended_without_doing_so() {
    let rig = Rig::new("contained-database-ended");
    let (path, state) = docker_of_databases(&rig);
    let run = heph::run_database::run_name(FIRST);
    let name = format!("heph-db-{run}");
    // What the executor made and did not remove. It carries another runs directory's label, so
    // that the sweep at the worker's start leaves it, and only the end of the run removes it.
    leave_a_database(&state, &name, std::path::Path::new("/another/runs"));
    let server = gives_once(FIRST, 1);
    let mut worker = rig.start_in(
        &server.address,
        &Executor::Completes,
        &[
            "--container",
            "test-image",
            "--container-network",
            "heph-run",
            "--container-proxy",
            "http://allowlist:3128",
        ],
        &[("PATH", &path)],
    );
    server.wait_for("the record", |s| {
        !s.to(&format!("/worker/workloads/{FIRST}/record"))
            .is_empty()
    });
    assert!(worker.stops().success(), "{}", worker.output());

    assert!(
        !state.join("containers").join(&name).exists(),
        "{}",
        worker.output()
    );
    assert!(!state.join("networks").join(&name).exists());
}

#[test]
fn a_run_is_told_of_the_caches_beside_the_runs_which_are_never_the_persons_own() {
    let rig = Rig::new("cache-dir");
    let server = gives_once(FIRST, 1);
    let mut worker = rig.start(&server.address, &Executor::Completes);
    server.wait_for("the record", |s| {
        !s.to(&format!("/worker/workloads/{FIRST}/record"))
            .is_empty()
    });
    assert!(worker.stops().success(), "{}", worker.output());

    let env = std::fs::read_to_string(rig.seen().join(format!("env-{FIRST}"))).expect("env");
    let given = env
        .lines()
        .find_map(|line| line.strip_prefix("HEPH_CACHE_DIR="))
        .expect("a cache directory");
    assert_eq!(std::path::Path::new(given), rig.home.0.join("caches"));
}

#[test]
fn a_run_that_fails_has_its_database_dropped_too() {
    let (rig, bin) = rig_with_postgres("database-failed");
    let server = gives_once(FIRST, 1);
    let mut worker = rig.start(&server.address, &Executor::BuildsThenEnds("OUTCOME_FAILED"));
    server.wait_for("the record", |s| {
        !s.to(&format!("/worker/workloads/{FIRST}/record"))
            .is_empty()
    });
    assert!(worker.stops().success(), "{}", worker.output());

    assert!(
        rig.seen().join(format!("env-{FIRST}")).is_file()
            && std::fs::read_to_string(rig.seen().join(format!("env-{FIRST}")))
                .expect("env")
                .contains("HEPH_RUN_DATABASE_URL="),
        "it was given one: {}",
        worker.output()
    );
    assert_eq!(held_databases(&rig, &bin), Vec::<String>::new());
}

/// The server binaries, with a `psql` that says of every role that it could drop what it did
/// not make. No role the runtime makes can, so this is the only way to meet the refusal.
fn bin_that_finds_roles_unsafe(rig: &Rig, real: &std::path::Path) -> PathBuf {
    let bin = rig.home.0.join("unsafe-bin");
    std::fs::create_dir_all(&bin).expect("a directory");
    for name in ["pg_ctl", "initdb", "postgres"] {
        std::os::unix::fs::symlink(real.join(name), bin.join(name)).expect("a link");
    }
    let psql = bin.join("psql");
    std::fs::write(
        &psql,
        format!(
            "#!/bin/sh\nsql=$(cat)\ncase \"$sql\" in\n*pg_has_role*) echo t ;;\n*) printf '%s' \"$sql\" | '{}' \"$@\" ;;\nesac\n",
            real.join("psql").display()
        ),
    )
    .expect("a script");
    std::fs::set_permissions(&psql, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    bin
}

#[test]
fn a_run_whose_role_could_drop_what_it_did_not_make_is_not_started_and_nothing_is_left() {
    let (mut rig, real) = rig_with_postgres("database-unsafe");
    rig.postgres = Some(bin_that_finds_roles_unsafe(&rig, &real));
    let server = gives_once(FIRST, 1);
    let mut worker = rig.start(&server.address, &Executor::Completes);
    let until = Instant::now() + Duration::from_secs(60);
    while !worker.output().contains("not started") && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(Duration::from_millis(500));
    let output = worker.output();
    assert!(worker.stops().success(), "{}", worker.output());

    assert!(
        output.contains("could drop a database the run did not make"),
        "it says why: {output}"
    );
    assert!(
        !rig.seen().join(format!("env-{FIRST}")).exists(),
        "the executor was started: {output}"
    );
    assert!(
        !rig.home
            .0
            .join("runs-postgres/data/postmaster.pid")
            .exists(),
        "the server was left running: {output}"
    );
    assert_eq!(
        held_databases(&rig, &real),
        Vec::<String>::new(),
        "{output}"
    );
}

/// The server binaries, with an `initdb` that takes a few seconds, as a cluster made for the
/// first time does.
fn bin_with_a_slow_initdb(rig: &Rig, real: &std::path::Path) -> PathBuf {
    let bin = rig.home.0.join("slow-bin");
    std::fs::create_dir_all(&bin).expect("a directory");
    for name in ["pg_ctl", "postgres", "psql"] {
        std::os::unix::fs::symlink(real.join(name), bin.join(name)).expect("a link");
    }
    let initdb = bin.join("initdb");
    std::fs::write(
        &initdb,
        format!(
            "#!/bin/sh\nsleep 3\nexec '{}' \"$@\"\n",
            real.join("initdb").display()
        ),
    )
    .expect("a script");
    std::fs::set_permissions(&initdb, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    bin
}

#[test]
fn a_run_waiting_for_its_database_keeps_its_lease_with_heartbeats() {
    let (mut rig, real) = rig_with_postgres("database-slow");
    rig.postgres = Some(bin_with_a_slow_initdb(&rig, &real));
    // A lease of two seconds is to be renewed about every half second.
    let server = Server::start(move |request| {
        if is_claim(request) {
            return given(FIRST, 1, 2);
        }
        ok()
    });
    let mut worker = rig.start(&server.address, &Executor::Completes);
    let until = Instant::now() + Duration::from_secs(60);
    while !worker.output().contains("running") && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(50));
    }
    let beats = server
        .to(&format!("/worker/workloads/{FIRST}/heartbeat"))
        .len();
    let output = worker.output();
    assert!(worker.stops().success(), "{}", worker.output());

    assert!(
        output.contains("running"),
        "the run was started at all: {output}"
    );
    assert!(
        beats >= 3,
        "{beats} heartbeats over a three second wait for a database: {output}"
    );
}

/// A completed run's checkout, written just now, so that only the sweep before a claim takes it.
fn just_completed(rig: &Rig, id: &str) -> PathBuf {
    let run = left_behind(rig, 12, id, 0);
    std::fs::write(
        run.join("record.json"),
        r#"{"outcome":"OUTCOME_COMPLETED"}"#,
    )
    .expect("a record");
    run
}

/// A control plane that gives one workload and says the given workloads are still needed.
fn gives_once_and_holds(held: &'static [&'static str]) -> Server {
    let taken = std::sync::atomic::AtomicBool::new(false);
    Server::start(move |request| {
        if is_claim(request) {
            if taken.swap(true, std::sync::atomic::Ordering::SeqCst) {
                return Answer::NoContent;
            }
            return given(FIRST, 1, 120);
        }
        if request.path == "/worker/workloads/held" {
            return Answer::Json(200, json!({ "held": held }).to_string());
        }
        ok()
    })
}

fn after_the_record(server: &Server) {
    server.wait_for("the record", |s| {
        !s.to(&format!("/worker/workloads/{FIRST}/record"))
            .is_empty()
    });
}

#[test]
fn the_sweep_before_a_claim_says_what_it_removed_and_how_much_it_freed() {
    let rig = Rig::new("sweep-says");
    let old = just_completed(&rig, OLD);
    let server = gives_once_and_holds(&[]);
    let mut worker = rig.start(&server.address, &Executor::Completes);
    after_the_record(&server);
    assert!(worker.stops().success(), "{}", worker.output());

    let output = worker.output();
    assert!(!old.join("work").exists(), "{output}");
    assert!(
        output.contains("removed 1 workspace of a run that is over, and freed"),
        "{output}"
    );
}

#[test]
fn the_sweep_before_a_claim_keeps_what_the_control_plane_still_holds() {
    let rig = Rig::new("sweep-held");
    let open = just_completed(&rig, OPEN_PULL_REQUEST);
    let old = just_completed(&rig, OLD);
    let server = gives_once_and_holds(&[OPEN_PULL_REQUEST]);
    let mut worker = rig.start(&server.address, &Executor::Completes);
    after_the_record(&server);
    assert!(worker.stops().success(), "{}", worker.output());

    assert!(!old.join("work").exists(), "{}", worker.output());
    assert!(
        open.join("work/target/big").is_file(),
        "{}",
        worker.output()
    );
}

#[test]
fn a_run_says_what_it_removed_of_its_own_workspace() {
    for (outcome, said) in [
        ("OUTCOME_COMPLETED", "removed the workspace of"),
        ("OUTCOME_FAILED", "removed the build output of"),
    ] {
        let rig = Rig::new(&format!("says-{}", outcome.to_lowercase()));
        let server = gives_once(FIRST, 1);
        let mut worker = rig.start(&server.address, &Executor::LeavesACheckout(outcome));
        after_the_record(&server);
        assert!(worker.stops().success(), "{}", worker.output());
        let output = worker.output();
        assert!(output.contains(said), "{outcome}: {output}");
        assert!(output.contains("and freed"), "{outcome}: {output}");
    }
}

#[test]
fn a_run_records_what_its_removal_freed_under_its_repository_for_the_next_claim_to_use() {
    for outcome in ["OUTCOME_COMPLETED", "OUTCOME_FAILED"] {
        let rig = Rig::new(&format!("records-{}", outcome.to_lowercase()));
        let server = gives_once(FIRST, 1);
        let mut worker = rig.start(&server.address, &Executor::LeavesACheckout(outcome));
        after_the_record(&server);
        assert!(worker.stops().success(), "{}", worker.output());
        let text = std::fs::read_to_string(rig.runs.join(".build-sizes.json"))
            .unwrap_or_else(|e| panic!("{outcome}: no record of sizes ({e}): {}", worker.output()));
        let rows: Vec<serde_json::Value> = serde_json::from_str(&text).expect("json");
        assert_eq!(rows.len(), 1, "{outcome}: {text}");
        assert!(
            rows[0]["bytes"].as_u64().is_some_and(|bytes| bytes > 0),
            "{text}"
        );
        let repository = rows[0]["repository"].as_str().expect("a repository");
        assert!(
            rig.runs.join(repository).is_dir(),
            "{repository} is a directory of runs"
        );
    }
}

/// An attempt of ticket 12 that the usage limit stopped two hours ago, which is past the hour
/// a finished run keeps its checkout.
fn a_limited_attempt_on(rig: &Rig) -> String {
    let base = a_failed_attempt_on(rig);
    let record = rig
        .runs
        .join("acme-widgets")
        .join(EARLIER)
        .join("record.json");
    std::fs::write(&record, r#"{"outcome":"OUTCOME_LIMITED"}"#).expect("a record");
    let then = std::time::SystemTime::now() - Duration::from_secs(7200);
    std::fs::File::options()
        .write(true)
        .open(&record)
        .and_then(|file| file.set_modified(then))
        .expect("an old time");
    base
}

#[test]
fn a_limited_run_that_is_still_held_is_continued_however_long_ago_it_stopped() {
    let rig = Rig::new("continues-limited");
    let base = a_limited_attempt_on(&rig);
    let given = Arc::new(Mutex::new(false));
    let server = Server::start(move |request| {
        if request.path == "/worker/workloads/held" {
            return Answer::Json(200, json!({ "held": [&EARLIER[3..]] }).to_string());
        }
        if is_claim(request) {
            let mut done = given.lock().expect("a lock");
            if *done {
                return Answer::NoContent;
            }
            *done = true;
            let mut retry = workload(FIRST);
            retry["repository"]["baseCommit"] = json!(base);
            return Answer::Json(
                200,
                json!({"workload": retry, "lease": {"seconds": 120}, "nextSequence": 1})
                    .to_string(),
            );
        }
        ok()
    });
    let mut worker = rig.start(&server.address, &Executor::RecordsWhatItContinued);

    let record = the_record_sent(&server);
    assert_eq!(
        record["continuedAttempt"],
        EARLIER[3..],
        "{}",
        worker.output()
    );
    worker.stops();
}

#[test]
fn nothing_is_removed_before_a_claim_when_the_control_plane_cannot_say_what_it_holds() {
    let rig = Rig::new("sweep-unknown");
    let old = just_completed(&rig, OLD);
    let given_already = std::sync::atomic::AtomicBool::new(false);
    let server = Server::start(move |request| {
        if request.path == "/worker/workloads/held" {
            return Answer::Json(500, "{}".to_owned());
        }
        if is_claim(request) {
            if given_already.swap(true, std::sync::atomic::Ordering::SeqCst) {
                return Answer::NoContent;
            }
            return given(FIRST, 1, 120);
        }
        ok()
    });
    let mut worker = rig.start(&server.address, &Executor::Completes);
    after_the_record(&server);
    assert!(worker.stops().success(), "{}", worker.output());

    assert!(old.join("work/target/big").is_file(), "{}", worker.output());
    assert!(
        worker.output().contains("none was removed"),
        "{}",
        worker.output()
    );
}

#[test]
fn the_sweep_before_a_claim_keeps_runs_for_as_long_as_the_flag_says() {
    let rig = Rig::new("sweep-window");
    // Failed two hours ago: past the default hour, and inside the 96 the flag gives.
    a_limited_attempt_on(&rig);
    let kept = rig.runs.join("acme-widgets").join(EARLIER).join("work");
    let server = gives_once_and_holds(&[]);
    let mut worker = rig.start_with(
        &server.address,
        &Executor::Completes,
        &["--keep-runs-hours", "96"],
    );
    after_the_record(&server);
    assert!(worker.stops().success(), "{}", worker.output());

    assert!(kept.is_dir(), "{}", worker.output());
}

// The old name took hours where it once took days, so a setting made for days is refused
// rather than read as hours and acted on by deleting.
#[test]
fn the_former_names_of_the_retention_setting_are_refused() {
    let rig = Rig::new("retention-former");
    let server = holds(&[]);
    let mut flag = rig.start_with(
        &server.address,
        &Executor::Completes,
        &["--keep-runs-for", "7"],
    );
    assert_eq!(flag.ends().code(), Some(3), "{}", flag.output());
    assert!(
        flag.output().contains("--keep-runs-hours"),
        "{}",
        flag.output()
    );
}

#[test]
fn a_worker_waits_for_a_reset_that_is_coming_and_claims_when_it_arrives() {
    let rig = Rig::new("limit-coming");
    let server = gives_two();
    let resets = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("the clock")
        .as_secs()
        + 6;
    let said = serde_json::to_string(&pbjson_types::Timestamp {
        seconds: i64::try_from(resets).expect("a time"),
        nanos: 0,
    })
    .expect("a timestamp");
    let said: &'static str = Box::leak(said.trim_matches('"').to_owned().into_boxed_str());
    let mut worker = rig.start(&server.address, &Executor::Limited(said));

    server.wait_for("the first record", |s| {
        !s.to(&format!("/worker/workloads/{FIRST}/record"))
            .is_empty()
    });
    assert!(
        server
            .to(&format!("/worker/workloads/{SECOND}/events"))
            .is_empty(),
        "it ran another before the reset"
    );
    server.wait_for("the second workload", |s| {
        !s.to(&format!("/worker/workloads/{SECOND}/record"))
            .is_empty()
    });
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("the clock")
        .as_secs();
    assert!(now >= resets, "{now} is before {resets}");
    assert!(worker.stops().success(), "{}", worker.output());
}

#[test]
fn a_limit_with_no_reset_time_stops_claiming_for_a_quarter_of_an_hour() {
    let rig = Rig::new("limit-unknown");
    let server = gives_two();
    let mut worker = rig.start(&server.address, &Executor::Limited(""));

    server.wait_for("the record", |s| {
        !s.to(&format!("/worker/workloads/{FIRST}/record"))
            .is_empty()
    });
    let claims = server.to("/worker/claim").len();
    waits_for_output(&worker, "the usage limit still holds");

    assert_eq!(
        server.to("/worker/claim").len(),
        claims,
        "{}",
        worker.output()
    );
    let output = worker.output();
    let stamp = output
        .split("claiming nothing until ")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .unwrap_or_else(|| panic!("no time to wait until in: {output}"));
    let until = epoch_of(stamp);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("the clock")
        .as_secs();
    let waits = until.saturating_sub(now);
    assert!(
        (14 * 60..=16 * 60).contains(&waits),
        "{waits} seconds, in: {output}"
    );
    assert!(worker.stops().success(), "{}", worker.output());
}

/// The seconds since the epoch of a time written `YYYY-MM-DDTHH:MM:SSZ`, in UTC.
fn epoch_of(text: &str) -> u64 {
    let number = |range: std::ops::Range<usize>| -> i64 {
        text[range]
            .parse()
            .unwrap_or_else(|_| panic!("a time: {text}"))
    };
    let (year, month, day) = (number(0..4), number(5..7), number(8..10));
    let (hour, minute, second) = (number(11..13), number(14..16), number(17..19));
    // Days from 1970-01-01 to the date, by the civil calendar's own arithmetic.
    let shifted = if month <= 2 { year - 1 } else { year };
    let era = shifted.div_euclid(400);
    let year_of_era = shifted - era * 400;
    let day_of_year = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    u64::try_from(days * 86_400 + hour * 3600 + minute * 60 + second).expect("after the epoch")
}

// A run the control plane lost and put back may come to the same worker, whose checkout of it
// still holds what the agent had done.
#[test]
fn a_run_given_again_to_the_worker_that_lost_it_starts_from_its_own_checkout() {
    let rig = Rig::new("resumes-own");
    let base = a_failed_attempt_on(&rig);
    let runs = rig.runs.join("acme-widgets");
    // The checkout of this very workload, with no record: the run was never heard to end.
    let lost = runs.join(format!("12-{FIRST}"));
    std::fs::create_dir_all(lost.join("work")).expect("a directory");
    std::fs::rename(
        runs.join(EARLIER).join("work").join(&EARLIER[3..]),
        lost.join("work").join(FIRST),
    )
    .expect("its checkout");
    std::fs::remove_dir_all(runs.join(EARLIER)).expect("no other attempt");
    let server = gives_a_retry_on(&base);
    let mut worker = rig.start(&server.address, &Executor::RecordsWhatItContinued);

    let record = the_record_sent(&server);

    assert_eq!(record["continuedAttempt"], FIRST, "{}", worker.output());
    let patch = std::fs::read_to_string(rig.seen().join(format!("patch-{FIRST}")))
        .expect("the executor was given a patch");
    assert!(patch.contains("refused.txt"), "{patch}");
    assert!(
        worker
            .output()
            .contains("continuing what this worker had of it"),
        "{}",
        worker.output()
    );
    worker.stops();
}

/// What the executor was started with for the one workload a worker was given, and what the worker
/// said when it started, with these arguments to `heph worker`.
fn executor_args_given(name: &str, extra: &[&str]) -> (Vec<String>, String) {
    let rig = Rig::new(name);
    let server = gives_once(FIRST, 1);
    let mut worker = rig.start_with(&server.address, &Executor::Completes, extra);
    server.wait_for("the record", |s| {
        !s.to(&format!("/worker/workloads/{FIRST}/record"))
            .is_empty()
    });
    let args = std::fs::read_to_string(rig.seen().join(format!("args-{FIRST}"))).expect("a file");
    assert!(worker.stops().success(), "{}", worker.output());
    (args.lines().map(str::to_owned).collect(), worker.output())
}

#[test]
fn a_worker_tells_its_executor_to_run_agents_only_in_a_container_unless_it_was_told_otherwise() {
    let (args, said) = executor_args_given("contained-default", &[]);

    assert!(args.iter().any(|a| a == "--require-container"), "{args:?}");
    assert!(!args.iter().any(|a| a == "--container"), "{args:?}");
    assert!(
        said.contains("agents run only in a container") && said.contains("no image"),
        "the start-up line says there is none: {said}"
    );
}

#[test]
fn a_worker_started_uncontained_does_not_require_one_and_says_so_when_it_starts() {
    let (args, said) = executor_args_given("contained-off", &["--uncontained"]);

    assert!(!args.iter().any(|a| a == "--require-container"), "{args:?}");
    assert!(
        said.contains("--uncontained") && said.contains("no filesystem or network boundary"),
        "the start-up line shows it: {said}"
    );
}

#[test]
fn a_worker_given_an_image_passes_it_and_what_goes_with_it_and_still_requires_one() {
    let (args, said) = executor_args_given(
        "contained-image",
        &[
            "--container",
            "agent-image",
            "--container-network",
            "heph-run",
            "--container-proxy",
            "http://allowlist:3128",
        ],
    );

    let value_of = |flag: &str| {
        let at = args
            .iter()
            .position(|a| a == flag)
            .unwrap_or_else(|| panic!("{flag}: {args:?}"));
        args[at + 1].clone()
    };
    assert_eq!(value_of("--container"), "agent-image");
    assert_eq!(value_of("--container-network"), "heph-run");
    assert_eq!(value_of("--container-proxy"), "http://allowlist:3128");
    assert!(args.iter().any(|a| a == "--require-container"), "{args:?}");
    assert!(said.contains("agent-image"), "{said}");
}

#[test]
fn a_worker_started_uncontained_while_the_environment_names_an_image_is_refused_before_anything_is_claimed()
 {
    let rig = Rig::new("contained-env-and-flag");
    let server = gives_once(FIRST, 1);
    let mut worker = rig.start_in(
        &server.address,
        &Executor::Completes,
        &["--uncontained"],
        &[("HEPH_CONTAINER", "agent-image")],
    );

    let status = worker.ends();
    assert!(!status.success(), "{}", worker.output());
    let said = worker.output();
    assert!(
        said.contains("HEPH_CONTAINER") && said.contains("--uncontained"),
        "{said}"
    );
    assert!(
        server.to("/worker/claim").is_empty(),
        "something was claimed"
    );
}

#[test]
fn an_image_named_only_in_the_environment_is_the_worker_image_and_is_still_required() {
    let rig = Rig::new("contained-env");
    let server = gives_once(FIRST, 1);
    let mut worker = rig.start_in(
        &server.address,
        &Executor::Completes,
        &[],
        &[("HEPH_CONTAINER", "agent-image")],
    );
    server.wait_for("the record", |s| {
        !s.to(&format!("/worker/workloads/{FIRST}/record"))
            .is_empty()
    });
    let args = std::fs::read_to_string(rig.seen().join(format!("args-{FIRST}"))).expect("a file");

    assert!(args.lines().any(|a| a == "--require-container"), "{args}");
    assert!(worker.stops().success(), "{}", worker.output());
    assert!(
        worker.output().contains("image agent-image"),
        "{}",
        worker.output()
    );
}

#[test]
fn an_empty_image_in_the_environment_is_no_image_and_a_container_is_still_required() {
    let rig = Rig::new("contained-empty");
    let server = gives_once(FIRST, 1);
    let mut worker = rig.start_in(
        &server.address,
        &Executor::Completes,
        &[],
        &[("HEPH_CONTAINER", "")],
    );
    server.wait_for("the record", |s| {
        !s.to(&format!("/worker/workloads/{FIRST}/record"))
            .is_empty()
    });
    let args = std::fs::read_to_string(rig.seen().join(format!("args-{FIRST}"))).expect("a file");

    assert!(args.lines().any(|a| a == "--require-container"), "{args}");
    assert!(worker.stops().success(), "{}", worker.output());
    let said = worker.output();
    assert!(
        said.contains("no image is set") && !said.contains("image agent"),
        "{said}"
    );
}

#[test]
fn every_slot_of_a_worker_with_two_is_required_to_run_its_agent_in_a_container() {
    let rig = Rig::new("contained-two-slots");
    let server = gives_two();
    let mut worker = rig.start_with(
        &server.address,
        &Executor::Completes,
        &["--workloads", "2", "--container", "agent-image"],
    );
    for id in [FIRST, SECOND] {
        server.wait_for("a record", |s| {
            !s.to(&format!("/worker/workloads/{id}/record")).is_empty()
        });
    }

    for id in [FIRST, SECOND] {
        let args = std::fs::read_to_string(rig.seen().join(format!("args-{id}"))).expect("a file");
        let lines: Vec<&str> = args.lines().collect();
        assert!(lines.contains(&"--require-container"), "{id}: {args}");
        assert!(lines.contains(&"agent-image"), "{id}: {args}");
    }
    assert!(worker.stops().success(), "{}", worker.output());
}

#[test]
fn a_worker_started_with_both_an_image_and_uncontained_is_refused_before_anything_is_claimed() {
    let rig = Rig::new("contained-both");
    let server = gives_once(FIRST, 1);
    let mut worker = rig.start_with(
        &server.address,
        &Executor::Completes,
        &["--container", "agent-image", "--uncontained"],
    );

    let status = worker.ends();
    assert!(!status.success(), "{}", worker.output());
    assert!(
        worker.output().contains("--uncontained"),
        "{}",
        worker.output()
    );
    assert!(
        server.to("/worker/claim").is_empty(),
        "something was claimed"
    );
}
