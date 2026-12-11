//! `heph watch`: reading a run's events from a control plane, read-only, until the run ends.
//!
//! The control plane is stood in for by a small server that serves a planned run's events the
//! way the real one does (the events after a cursor, a page at a time) and keeps every request,
//! so this proves what the command asks for and prints, and not what the real control plane
//! does. The real control plane's three reads a token may make are proved in its own tests.

mod common;

use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex};

use common::Scratch;
use common::link::{Answer, Request, Server};
use serde_json::{Value, json};

const TOKEN: &str = "hdt_the-device-token-0123456789";
const RUN: &str = "0d7a1c3e-6f2b-4b8a-9a31-2f6c9e1d4b55";
const NEWER: &str = "7e1b2c3d-1111-4222-8333-444455556666";
const GITHUB_SECRET: &str = "ghs_a-github-secret-aaaaaaaa";
const MODEL_SECRET: &str = "sk-ant-a-model-key-bbbbbbbb";
const FILE_SECRET: &str = "contents-of-a-private-file-cccccccc";
const QUESTION_SECRET: &str = "a-question-that-quotes-dddddddd";

/// One event as the control plane writes it.
fn event(sequence: u64, kind: &str, body: &Value) -> Value {
    json!({
        "sequence": sequence,
        "time": format!("2026-12-11T10:00:{sequence:02}.000000Z"),
        "kind": kind,
        "event": {
            "workloadId": RUN,
            "sequence": sequence.to_string(),
            "time": format!("2026-12-11T10:00:{sequence:02}Z"),
            kind: body,
        },
    })
}

/// A run that has all there is to see in one: the agent speaking, a tool, the gates, a lens and
/// the states, with what the page never shows planted in the places it would be.
fn a_run() -> Vec<Value> {
    let bodies = [
        ("started", json!({"executorVersion": "1.2.3"})),
        (
            "workspaceReady",
            json!({"path": format!("/work/{FILE_SECRET}"), "commit": "abc"}),
        ),
        ("agentMessage", json!({"text": "I will read the spec."})),
        (
            "toolCall",
            json!({"id": "t1", "name": "Read", "input": {"file_path": "/x", "token": GITHUB_SECRET}}),
        ),
        (
            "toolResult",
            json!({"callId": "t1", "output": format!("{FILE_SECRET} {MODEL_SECRET}"), "isError": false}),
        ),
        ("heartbeat", json!({})),
        ("cost", json!({"amount": 0.5, "unit": "UNIT_USD"})),
        ("gateStarted", json!({"name": "format"})),
        (
            "gateFinished",
            json!({"name": "format", "result": {"outcome": "passed", "command": ["just", GITHUB_SECRET]}}),
        ),
        (
            "stepStarted",
            json!({"kind": "KIND_REVIEW", "round": 1, "lens": "rust"}),
        ),
        (
            "stepFinished",
            json!({"kind": "KIND_REVIEW", "round": 1, "lens": "rust", "verdict": "pass"}),
        ),
        (
            "pullRequestOpened",
            json!({"number": "42", "url": "https://x"}),
        ),
        (
            "finished",
            json!({"outcome": "OUTCOME_BLOCKED", "reason": format!("stopped near {MODEL_SECRET}"), "question": QUESTION_SECRET}),
        ),
    ];
    bodies
        .iter()
        .enumerate()
        .map(|(index, (kind, body))| event(u64::try_from(index).unwrap_or(0) + 1, kind, body))
        .collect()
}

/// The `after` and `limit` a request asked for.
fn query_of(request: &Request) -> (u64, usize) {
    let query = request.path.split_once('?').map_or("", |(_, query)| query);
    let value = |name: &str| {
        query
            .split('&')
            .find_map(|pair| pair.strip_prefix(&format!("{name}=")))
            .and_then(|text| text.parse::<u64>().ok())
    };
    (
        value("after").unwrap_or(0),
        value("limit").map_or(500, |limit| usize::try_from(limit).unwrap_or(500)),
    )
}

/// How a stand-in control plane answers about one run.
struct Plan {
    id: &'static str,
    events: Vec<Value>,
    /// How many events more are there after each time they are asked for.
    reveal: usize,
    /// The run's state once every event is out.
    ended_as: &'static str,
}

impl Plan {
    fn new(events: Vec<Value>) -> Self {
        Self {
            id: RUN,
            events,
            reveal: 3,
            ended_as: "completed",
        }
    }

    fn serve(self) -> Server {
        let asked = Arc::new(Mutex::new(0_usize));
        Server::start(move |request: &Request| {
            let path = request.path.split('?').next().unwrap_or_default();
            if path == format!("/api/workloads/{}/events", self.id) {
                let mut asked = asked.lock().expect("the count");
                *asked += 1;
                let out = (*asked * self.reveal).min(self.events.len());
                let (after, limit) = query_of(request);
                let page: Vec<&Value> = self.events[..out]
                    .iter()
                    .filter(|event| event["sequence"].as_u64().unwrap_or(0) > after)
                    .take(limit)
                    .collect();
                return Answer::Json(200, json!({"events": page, "next": null}).to_string());
            }
            if path == format!("/api/workloads/{}", self.id) {
                let out = (*asked.lock().expect("the count") * self.reveal).min(self.events.len());
                let state = if out == self.events.len() {
                    self.ended_as
                } else {
                    "running"
                };
                return Answer::Json(200, json!({"id": self.id, "state": state}).to_string());
            }
            Answer::Json(404, json!({"error": "not found"}).to_string())
        })
    }
}

struct Run {
    output: Output,
}

impl Run {
    fn stdout(&self) -> String {
        String::from_utf8_lossy(&self.output.stdout).into_owned()
    }

    fn stderr(&self) -> String {
        String::from_utf8_lossy(&self.output.stderr).into_owned()
    }

    fn code(&self) -> i32 {
        self.output.status.code().expect("an exit code")
    }

    fn lines(&self) -> Vec<String> {
        self.stdout().lines().map(str::to_owned).collect()
    }
}

/// Run `heph watch` against a control plane, from `directory`, with a device token unless
/// `token` is none.
fn watch(
    address: &str,
    arguments: &[&str],
    directory: &Path,
    token: Option<&str>,
    extra: &[&str],
) -> Run {
    let mut command = Command::new(env!("CARGO_BIN_EXE_heph"));
    common::without_heph_variables(&mut command);
    command
        .current_dir(directory)
        .arg("watch")
        .args(arguments)
        .args(["--control-plane", address, "--interval-ms", "20"])
        .args(extra)
        .env("HOME", directory)
        .env("XDG_CONFIG_HOME", directory.join("config"))
        .env_remove("HEPH_WORKER_TOKEN_FILE")
        .stdin(Stdio::null());
    match token {
        Some(token) => command.env("HEPH_WORKER_TOKEN", token),
        None => command.env_remove("HEPH_WORKER_TOKEN"),
    };
    Run {
        output: command.output().expect("the heph binary to run"),
    }
}

fn plain(run: &Run) -> String {
    format!("{}\n{}", run.stdout(), run.stderr())
}

#[test]
fn a_runs_events_arrive_in_order_and_the_command_ends_with_the_run() {
    let scratch = Scratch::new("watch-order");
    let server = Plan::new(a_run()).serve();

    let run = watch(&server.address, &[RUN], &scratch.0, Some(TOKEN), &[]);

    assert_eq!(run.code(), 0, "{}", run.stderr());
    let said = run.lines();
    let expected = [
        "Executor 1.2.3 started",
        "Workspace ready",
        "I will read the spec.",
        "Called Read",
        "A tool returned",
        "Gate format started",
        "Gate format: passed",
        "Step started: review, round 1, rust",
        "Step finished: review, round 1, rust: pass",
        "Opened pull request #42",
        "Finished: blocked",
    ];
    assert_eq!(said.len(), expected.len(), "one line for each: {said:#?}");
    for (line, expected) in said.iter().zip(expected) {
        assert!(
            line.ends_with(expected),
            "{line:?} should end with {expected:?}"
        );
    }
    assert!(said[0].starts_with("2026-12-11T10:00:01Z"), "{}", said[0]);
}

#[test]
fn it_only_reads_and_every_request_carries_the_token() {
    let scratch = Scratch::new("watch-read-only");
    let server = Plan::new(a_run()).serve();

    let run = watch(&server.address, &[RUN], &scratch.0, Some(TOKEN), &[]);
    assert_eq!(run.code(), 0, "{}", run.stderr());

    let requests = server.requests();
    assert!(!requests.is_empty());
    for request in &requests {
        assert_eq!(
            request.authorization.as_deref(),
            Some(format!("Bearer {TOKEN}").as_str()),
            "{}",
            request.path
        );
        assert!(
            request.path.starts_with("/api/workloads/"),
            "only a run's own routes are read: {}",
            request.path
        );
        assert!(
            String::from_utf8_lossy(&request.raw).starts_with("GET "),
            "{}",
            request.path
        );
        assert_eq!(request.body, "");
    }
    assert!(!String::from_utf8_lossy(&server.traffic()).contains("POST "));
}

#[test]
fn the_cursor_is_the_last_event_seen_and_never_repeats_or_skips_one() {
    let scratch = Scratch::new("watch-cursor");
    let server = Plan::new(a_run()).serve();

    let run = watch(&server.address, &[RUN], &scratch.0, Some(TOKEN), &[]);
    assert_eq!(run.code(), 0, "{}", run.stderr());

    // The plan gives three events each time it is asked, and the command asks again after the
    // last it was given.
    let asked: Vec<u64> = server
        .requests()
        .iter()
        .filter(|request| request.path.contains("/events"))
        .map(|request| query_of(request).0)
        .collect();
    assert_eq!(asked, vec![0, 3, 6, 9, 12], "{asked:?}");
}

#[test]
fn a_page_that_repeats_what_was_seen_is_not_printed_twice() {
    let scratch = Scratch::new("watch-overlap");
    let events = a_run();
    let server = Server::start(move |request: &Request| {
        let path = request.path.split('?').next().unwrap_or_default();
        if path.ends_with("/events") {
            // A server that answers from one earlier than it was asked, as one with an off-by-one
            // would, and never says there is no more.
            let (after, _) = query_of(request);
            let from = after.saturating_sub(1);
            let page: Vec<&Value> = events
                .iter()
                .filter(|event| event["sequence"].as_u64().unwrap_or(0) > from)
                .take(4)
                .collect();
            return Answer::Json(200, json!({"events": page, "next": null}).to_string());
        }
        Answer::Json(200, json!({"id": RUN, "state": "completed"}).to_string())
    });

    let run = watch(&server.address, &[RUN], &scratch.0, Some(TOKEN), &[]);

    assert_eq!(run.code(), 0, "{}", run.stderr());
    assert_eq!(run.lines().len(), 11, "{:#?}", run.lines());
}

#[test]
fn a_secret_the_page_does_not_show_is_not_printed() {
    let scratch = Scratch::new("watch-secrets");
    for arguments in [&[RUN][..], &[RUN, "--json"][..]] {
        let server = Plan::new(a_run()).serve();
        let run = watch(&server.address, arguments, &scratch.0, Some(TOKEN), &[]);
        assert_eq!(run.code(), 0, "{}", run.stderr());
        let everything = plain(&run);
        for secret in [GITHUB_SECRET, MODEL_SECRET, FILE_SECRET, QUESTION_SECRET] {
            assert!(
                !everything.contains(secret),
                "{secret} was printed with {arguments:?}:\n{everything}"
            );
        }
        assert!(!everything.contains(TOKEN));
    }
}

#[test]
fn what_the_agent_said_has_no_terminal_escapes_and_is_one_line() {
    let scratch = Scratch::new("watch-escapes");
    let said = event(
        1,
        "agentMessage",
        &json!({"text": "first\nsecond \u{1b}[31mred\u{1b}[0m\u{7} third"}),
    );
    let server = Plan {
        reveal: 5,
        ..Plan::new(vec![said])
    }
    .serve();

    let run = watch(&server.address, &[RUN], &scratch.0, Some(TOKEN), &[]);

    assert_eq!(run.code(), 0, "{}", run.stderr());
    let lines = run.lines();
    assert_eq!(lines.len(), 1, "{lines:#?}");
    assert!(
        lines[0].ends_with("first second red third"),
        "{:?}",
        lines[0]
    );
    assert!(!run.stdout().contains('\u{1b}'));
}

#[test]
fn json_gives_each_event_on_a_line_in_the_form_the_page_reads() {
    let scratch = Scratch::new("watch-json");
    let server = Plan::new(a_run()).serve();

    let run = watch(
        &server.address,
        &[RUN, "--json"],
        &scratch.0,
        Some(TOKEN),
        &[],
    );

    assert_eq!(run.code(), 0, "{}", run.stderr());
    let events: Vec<Value> = run
        .lines()
        .iter()
        .map(|line| serde_json::from_str(line).expect("a JSON line"))
        .collect();
    let sequences: Vec<u64> = events
        .iter()
        .map(|event| event["sequence"].as_u64().expect("a sequence"))
        .collect();
    assert_eq!(sequences, (1..=13).collect::<Vec<_>>());
    assert_eq!(events[2]["kind"], "agentMessage");
    assert_eq!(
        events[2]["event"]["agentMessage"]["text"],
        "I will read the spec."
    );
    assert_eq!(events[3]["event"]["toolCall"]["name"], "Read");
    assert!(events[3]["event"]["toolCall"].get("input").is_none());
    assert_eq!(
        events[12]["event"]["finished"]["outcome"],
        "OUTCOME_BLOCKED"
    );
}

#[test]
fn a_run_that_has_ended_prints_what_it_has_and_exits() {
    let scratch = Scratch::new("watch-ended");
    let server = Plan {
        reveal: 100,
        ..Plan::new(a_run())
    }
    .serve();

    let run = watch(&server.address, &[RUN], &scratch.0, Some(TOKEN), &[]);

    assert_eq!(run.code(), 0, "{}", run.stderr());
    assert_eq!(run.lines().len(), 11);
    assert_eq!(
        server.requests().len(),
        1,
        "one read of the events was all it took"
    );
}

#[test]
fn a_run_that_ended_with_no_finishing_event_ends_the_command_by_its_state() {
    let scratch = Scratch::new("watch-cancelled");
    let events = vec![event(1, "started", &json!({"executorVersion": "1"}))];
    let server = Plan {
        ended_as: "cancelled",
        ..Plan::new(events)
    }
    .serve();

    let run = watch(&server.address, &[RUN], &scratch.0, Some(TOKEN), &[]);

    assert_eq!(run.code(), 0, "{}", run.stderr());
    assert_eq!(run.lines().len(), 1, "{:#?}", run.lines());
}

#[test]
fn a_run_still_going_is_followed_until_it_ends() {
    let scratch = Scratch::new("watch-following");
    let polls = Arc::new(Mutex::new(0_usize));
    let events = a_run();
    let server = Server::start(move |request: &Request| {
        let path = request.path.split('?').next().unwrap_or_default();
        if path.ends_with("/events") {
            let mut polls = polls.lock().expect("the count");
            *polls += 1;
            // Nothing for the first three looks, then everything and the end.
            let page: Vec<&Value> = if *polls > 3 {
                let (after, _) = query_of(request);
                events
                    .iter()
                    .filter(|event| event["sequence"].as_u64().unwrap_or(0) > after)
                    .collect()
            } else {
                Vec::new()
            };
            return Answer::Json(200, json!({"events": page, "next": null}).to_string());
        }
        Answer::Json(200, json!({"id": RUN, "state": "running"}).to_string())
    });

    let run = watch(&server.address, &[RUN], &scratch.0, Some(TOKEN), &[]);

    assert_eq!(run.code(), 0, "{}", run.stderr());
    assert_eq!(run.lines().len(), 11);
}

#[test]
fn a_ticket_is_resolved_to_its_newest_run_in_the_repository_given() {
    let scratch = Scratch::new("watch-ticket");
    let newer_events: Vec<Value> = a_run().into_iter().take(3).collect();
    let server = Server::start(move |request: &Request| {
        let path = request.path.split('?').next().unwrap_or_default();
        if path == "/api/tickets/acme/widgets/12" {
            return Answer::Json(
                200,
                json!({"workloads": [
                    {"id": RUN, "state": "completed", "created_at": "2026-12-10T10:00:00Z"},
                    {"id": NEWER, "state": "running", "created_at": "2026-12-11T10:00:00Z"},
                ]})
                .to_string(),
            );
        }
        if path == format!("/api/workloads/{NEWER}/events") {
            return Answer::Json(
                200,
                json!({"events": newer_events, "next": null}).to_string(),
            );
        }
        if path == format!("/api/workloads/{NEWER}") {
            return Answer::Json(200, json!({"id": NEWER, "state": "completed"}).to_string());
        }
        Answer::Json(404, json!({"error": "not found"}).to_string())
    });

    let run = watch(
        &server.address,
        &["12", "--repo", "acme/widgets"],
        &scratch.0,
        Some(TOKEN),
        &[],
    );

    assert_eq!(run.code(), 0, "{}", run.stderr());
    assert_eq!(run.lines().len(), 3, "{:#?}", run.lines());
    assert!(
        server
            .requests()
            .iter()
            .all(|request| !request.path.contains(RUN)),
        "the older run is not read"
    );
}

#[test]
fn a_ticket_names_its_repository_from_the_remote_of_the_directory_it_is_run_in() {
    let scratch = Scratch::new("watch-remote");
    let git = |arguments: &[&str]| {
        let status = Command::new("git")
            .current_dir(&scratch.0)
            .args(arguments)
            .status()
            .expect("git");
        assert!(status.success());
    };
    git(&["init", "-q"]);
    git(&[
        "remote",
        "add",
        "origin",
        "https://github.com/acme/widgets.git",
    ]);
    let server = Server::start(move |request: &Request| {
        if request.path == "/api/tickets/acme/widgets/12" {
            return Answer::Json(
                200,
                json!({"workloads": [{"id": NEWER, "state": "completed"}]}).to_string(),
            );
        }
        if request
            .path
            .starts_with(&format!("/api/workloads/{NEWER}/events"))
        {
            return Answer::Json(200, json!({"events": [], "next": null}).to_string());
        }
        Answer::Json(200, json!({"id": NEWER, "state": "completed"}).to_string())
    });

    let run = watch(&server.address, &["12"], &scratch.0, Some(TOKEN), &[]);

    assert_eq!(run.code(), 0, "{}", run.stderr());
    assert!(
        server
            .requests()
            .iter()
            .any(|request| request.path == "/api/tickets/acme/widgets/12")
    );
}

#[test]
fn a_ticket_with_no_repository_to_take_is_a_usage_error_that_says_so() {
    let scratch = Scratch::new("watch-no-repository");
    let server = Plan::new(a_run()).serve();

    let run = watch(&server.address, &["12"], &scratch.0, Some(TOKEN), &[]);

    assert_ne!(run.code(), 0);
    assert!(run.stderr().contains("--repo"), "{}", run.stderr());
    assert!(server.requests().is_empty());
}

#[test]
fn a_caller_the_control_plane_does_not_accept_is_refused_with_a_message_and_prints_nothing() {
    let scratch = Scratch::new("watch-unauthorised");
    let server = Server::start(|_: &Request| {
        Answer::Json(401, json!({"error": "not signed in"}).to_string())
    });

    let run = watch(&server.address, &[RUN], &scratch.0, Some(TOKEN), &[]);

    assert_eq!(run.code(), 1);
    assert!(run.stdout().is_empty(), "{}", run.stdout());
    assert!(
        run.stderr().contains("does not accept the token"),
        "{}",
        run.stderr()
    );
    assert!(!plain(&run).contains(TOKEN));
    assert_eq!(server.requests().len(), 1, "it does not try again");
}

#[test]
fn no_token_at_all_says_where_to_put_one_and_asks_nothing() {
    let scratch = Scratch::new("watch-no-token");
    let server = Plan::new(a_run()).serve();

    let run = watch(&server.address, &[RUN], &scratch.0, None, &[]);

    assert_ne!(run.code(), 0);
    assert!(
        run.stderr().contains("HEPH_WORKER_TOKEN"),
        "{}",
        run.stderr()
    );
    assert!(server.requests().is_empty());
}

#[test]
fn a_run_that_is_not_there_is_refused_with_a_message() {
    let scratch = Scratch::new("watch-unknown");
    let server =
        Server::start(|_: &Request| Answer::Json(404, json!({"error": "not found"}).to_string()));

    let run = watch(&server.address, &[RUN], &scratch.0, Some(TOKEN), &[]);

    assert_eq!(run.code(), 1);
    assert_eq!(run.stdout(), "");
    assert!(
        run.stderr().contains("no run") && run.stderr().contains(RUN),
        "{}",
        run.stderr()
    );

    let ticket = watch(
        &server.address,
        &["999", "--repo", "acme/widgets"],
        &scratch.0,
        Some(TOKEN),
        &[],
    );
    assert_eq!(ticket.code(), 1);
    assert!(
        ticket.stderr().contains("no run") && ticket.stderr().contains("#999"),
        "{}",
        ticket.stderr()
    );
}

#[test]
fn a_control_plane_that_cannot_be_reached_is_said_to_be_so_after_some_tries() {
    let scratch = Scratch::new("watch-unreachable");
    let server =
        Server::start(|_: &Request| Answer::Json(503, json!({"error": "down"}).to_string()));

    let run = watch(&server.address, &[RUN], &scratch.0, Some(TOKEN), &[]);

    assert_eq!(run.code(), 3);
    assert_eq!(run.stdout(), "");
    assert!(run.stderr().contains("503"), "{}", run.stderr());
}

#[test]
fn trouble_that_passes_is_waited_out_without_losing_or_repeating_an_event() {
    let scratch = Scratch::new("watch-trouble");
    let asked = Arc::new(Mutex::new(0_usize));
    let events = a_run();
    let server = Server::start(move |request: &Request| {
        let path = request.path.split('?').next().unwrap_or_default();
        if path.ends_with("/events") {
            let mut asked = asked.lock().expect("the count");
            *asked += 1;
            if (*asked).is_multiple_of(2) {
                return Answer::Json(502, "bad gateway".to_owned());
            }
            let (after, _) = query_of(request);
            let page: Vec<&Value> = events
                .iter()
                .filter(|event| event["sequence"].as_u64().unwrap_or(0) > after)
                .take(4)
                .collect();
            return Answer::Json(200, json!({"events": page, "next": null}).to_string());
        }
        Answer::Json(200, json!({"id": RUN, "state": "completed"}).to_string())
    });

    let run = watch(&server.address, &[RUN], &scratch.0, Some(TOKEN), &[]);

    assert_eq!(run.code(), 0, "{}", run.stderr());
    assert_eq!(run.lines().len(), 11, "{:#?}", run.lines());
}

#[test]
fn what_is_not_a_run_or_a_ticket_is_a_usage_error() {
    let scratch = Scratch::new("watch-usage");
    let server = Plan::new(a_run()).serve();

    for arguments in [&[][..], &["not-a-run"][..], &["0"][..], &[RUN, "12"][..]] {
        let run = watch(&server.address, arguments, &scratch.0, Some(TOKEN), &[]);
        assert_eq!(run.code(), 2, "{arguments:?}: {}", run.stderr());
    }
    assert!(server.requests().is_empty());
}
