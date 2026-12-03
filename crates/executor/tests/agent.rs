//! What the executor does with an agent that runs as a process: the environment
//! it holds, the limits it runs under, and what becomes of the workload when it
//! goes wrong.

mod common;

// What these tests ask is that a run that was to be stopped ends, and not how fast: the agent or
// gate waits an hour, only being stopped ends it, and the harness gives up on a run that has not
// ended in 300 seconds. Measured with `heph load` on one machine (14 cores, 7 loops), the old
// tests (a 20 second bound on the stop) and these both passed in 6.4 s, 5.3 s and 1.8 s for the
// agent, gate and run binaries; the old ones could not be made to fail by a bounded load, and
// failed only on a runner where every test was ten times slower.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use common::{Ran, Scratch, finished, kinds, manifest, run_with, run_with_env, source, workload};
use contracts::v1alpha1::event::Kind;
use contracts::v1alpha1::finished::Outcome;
use serde_json::{Value, json};

/// The arguments that run `script` as the stub agent.
fn agent(script: &str) -> Vec<String> {
    vec![
        "--agent-command".to_owned(),
        json!(["sh", "-c", script]).to_string(),
    ]
}

fn as_args(arguments: &[String]) -> Vec<&str> {
    arguments.iter().map(String::as_str).collect()
}

/// A line of shell that prints one agent event.
fn say(text: &str) -> String {
    format!("echo '{}'", json!({"agentMessage": {"text": text}}))
}

fn cost(unit: &str, amount: f64) -> String {
    format!(
        "echo '{}'",
        json!({"cost": {"unit": unit, "amount": amount, "source": "SOURCE_REPORTED_BY_RUNTIME"}})
    )
}

/// A manifest with one gate that leaves a file if it runs.
fn with_a_gate() -> String {
    manifest(&[])
        + "\n[gates.marker]\nrun = [\"sh\", \"-c\", \"touch gate-ran\"]\ntimeout_seconds = 30\n"
}

fn ran(name: &str, edit: impl FnOnce(&mut Value), script: &str, extra: &[&str]) -> Ran {
    let scratch = Scratch::new(name);
    let (_, commit) = source(&scratch, &with_a_gate());
    let mut value = workload(&commit);
    edit(&mut value);
    let mut arguments = agent(script);
    arguments.extend(extra.iter().map(|a| (*a).to_owned()));
    run_with(scratch, &value, None, &as_args(&arguments))
}

fn workspace_of(ran: &Ran) -> PathBuf {
    let events = ran.events();
    let Some(Kind::WorkspaceReady(ready)) = events[1].kind.as_ref() else {
        panic!("no workspace_ready: {:?}", kinds(&events));
    };
    PathBuf::from(&ready.path)
}

fn no_gate_ran(ran: &Ran) {
    assert!(
        !workspace_of(ran).join("gate-ran").exists(),
        "a gate ran, though the agent did not finish its work"
    );
    assert!(
        !kinds(&ran.events()).contains(&"gate_started"),
        "gates were announced"
    );
}

fn alive(pid: &str) -> bool {
    std::process::Command::new("kill")
        .args(["-0", pid])
        .stderr(std::process::Stdio::null())
        .status()
        .expect("kill")
        .success()
}

#[test]
fn the_agent_holds_only_the_variables_its_adapter_names() {
    let scratch = Scratch::new("agent-env");
    let (_, commit) = source(&scratch, &manifest(&[]));
    let script = r#"printf '{"agentMessage":{"text":"%s|%s"}}\n' "${HEPH_TEST_NAMED:-none}" "${HEPH_TEST_UNNAMED:-none}""#;
    let mut arguments = agent(script);
    arguments.extend(["--agent-env".to_owned(), "HEPH_TEST_NAMED".to_owned()]);

    let ran = run_with_env(
        scratch,
        &workload(&commit),
        None,
        &as_args(&arguments),
        &[("HEPH_TEST_NAMED", "yes"), ("HEPH_TEST_UNNAMED", "secret")],
    );

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    let events = ran.events();
    let Some(Kind::AgentMessage(message)) = events[2].kind.as_ref() else {
        panic!("{:?}", kinds(&events));
    };
    assert_eq!(message.text, "yes|none");
}

#[test]
fn the_agent_runs_in_the_workspace() {
    let ran = ran(
        "agent-cwd",
        |_| {},
        r#"printf '{"agentMessage":{"text":"%s"}}\n' "$(pwd)""#,
        &[],
    );

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    let events = ran.events();
    let Some(Kind::AgentMessage(message)) = events[2].kind.as_ref() else {
        panic!("{:?}", kinds(&events));
    };
    assert_eq!(
        PathBuf::from(&message.text).canonicalize().expect("a path"),
        workspace_of(&ran).canonicalize().expect("a path")
    );
}

#[test]
fn heartbeats_are_written_while_the_agent_is_quiet_and_the_sequence_stays_gapless() {
    let script = format!("{}; sleep 3; {}", say("one"), say("two"));
    let ran = ran(
        "agent-heartbeat",
        |_| {},
        &script,
        &["--heartbeat-seconds", "1"],
    );

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    let events = ran.events();
    let kinds = kinds(&events);
    let first = kinds
        .iter()
        .position(|k| *k == "agent_message")
        .expect("one");
    let second = kinds
        .iter()
        .rposition(|k| *k == "agent_message")
        .expect("two");
    let beats = kinds[first..second]
        .iter()
        .filter(|k| **k == "heartbeat")
        .count();
    assert!(beats >= 2, "heartbeats between the two messages: {beats}");
    for (index, event) in events.iter().enumerate() {
        assert_eq!(event.sequence, index as u64 + 1);
    }
}

#[test]
fn a_timeout_stops_the_agent_and_what_it_started_ends_timed_out_and_runs_no_gates() {
    // The agent waits for an hour: only being stopped ends it, and the run ending is the proof.
    let ran = ran(
        "agent-timeout",
        |w| w["limits"]["timeout"] = json!("1s"),
        &format!(
            "{}; sleep 3600 >/dev/null 2>&1 & echo $! > child.pid; wait",
            say("working")
        ),
        &[],
    );

    let events = ran.events();
    let (outcome, reason) = finished(&events);
    assert_eq!(outcome, Outcome::TimedOut);
    assert!(reason.contains("timeout"), "{reason}");
    assert_eq!(ran.record().outcome, Outcome::TimedOut as i32);
    no_gate_ran(&ran);
    let pid = std::fs::read_to_string(workspace_of(&ran).join("child.pid"))
        .expect("a pid")
        .trim()
        .to_owned();
    let deadline = Instant::now() + Duration::from_secs(60);
    while alive(&pid) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!alive(&pid), "the agent's child {pid} outlived it");
}

/// A script that starts a loop in a process group of its own, as a shell with job control does,
/// so that stopping the agent's own group does not reach it, and writes its pid down.
fn leaves_a_loop() -> String {
    format!(
        "set -m; (while :; do sleep 1; done) >/dev/null 2>&1 & echo $! > loop.pid; {}",
        say("started a loop")
    )
}

fn assert_the_loop_was_stopped(ran: &Ran) {
    let pid = std::fs::read_to_string(workspace_of(ran).join("loop.pid"))
        .expect("a pid")
        .trim()
        .to_owned();
    let deadline = Instant::now() + Duration::from_secs(60);
    while alive(&pid) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    let still = alive(&pid);
    if still {
        let _ = std::process::Command::new("kill")
            .args(["-9", &pid])
            .status();
    }
    assert!(!still, "the loop {pid} the agent left outlived the run");
}

#[test]
fn a_background_loop_the_agent_leaves_running_is_stopped_when_the_run_ends() {
    let ran = ran("agent-loop", |_| {}, &leaves_a_loop(), &[]);

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    assert_the_loop_was_stopped(&ran);
}

#[test]
fn a_timed_out_run_leaves_no_loop_running_and_reports_the_load_average() {
    let ran = ran(
        "agent-timeout-loop",
        |w| w["limits"]["timeout"] = json!("2s"),
        &format!("{}; sleep 60", leaves_a_loop()),
        &[],
    );

    let (outcome, reason) = finished(&ran.events());
    assert_eq!(outcome, Outcome::TimedOut);
    assert!(reason.contains("load average"), "{reason}");
    assert_the_loop_was_stopped(&ran);
}

#[test]
fn a_spent_budget_stops_the_agent_and_ends_failed_naming_the_budget() {
    let script = format!(
        "{}; {}; sleep 3600",
        cost("COST_UNIT_USD", 0.6),
        cost("COST_UNIT_USD", 0.6)
    );
    let ran = ran(
        "agent-budget",
        |w| w["limits"]["budget"]["amount"] = json!(1.0),
        &script,
        &[],
    );

    let events = ran.events();
    let (outcome, reason) = finished(&events);
    assert_eq!(outcome, Outcome::Failed);
    assert!(reason.contains("budget"), "{reason}");
    assert_eq!(
        kinds(&events).iter().filter(|k| **k == "cost").count(),
        2,
        "the cost that passed the budget is recorded"
    );
    no_gate_ran(&ran);
}

#[test]
fn a_cost_in_another_unit_does_not_count_against_the_budget() {
    let script = format!("{}; {}", cost("COST_UNIT_TOKENS", 1.0e9), say("done"));
    let ran = ran(
        "agent-units",
        |w| w["limits"]["budget"]["amount"] = json!(1.0),
        &script,
        &[],
    );

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    assert_eq!(finished(&ran.events()).0, Outcome::Completed);
}

#[test]
fn an_agent_that_exits_non_zero_or_cannot_start_fails_the_workload_and_runs_no_gates() {
    let ran = ran(
        "agent-exit",
        |_| {},
        &format!("{}; exit 3", say("oops")),
        &[],
    );
    let (outcome, reason) = finished(&ran.events());
    assert_eq!(outcome, Outcome::Failed);
    assert!(reason.contains("code 3"), "{reason}");
    no_gate_ran(&ran);

    let scratch = Scratch::new("agent-missing");
    let (_, commit) = source(&scratch, &manifest(&[]));
    let missing = run_with(
        scratch,
        &workload(&commit),
        None,
        &[
            "--agent-command",
            &json!(["no-such-program-anywhere"]).to_string(),
        ],
    );
    let (outcome, reason) = finished(&missing.events());
    assert_eq!(outcome, Outcome::Failed);
    assert!(reason.contains("started"), "{reason}");
}

#[test]
fn a_line_that_is_not_an_event_or_is_the_executors_own_kind_fails_the_workload() {
    let ran_a = ran("agent-notjson", |_| {}, "echo 'not json'", &[]);
    let (outcome, reason) = finished(&ran_a.events());
    assert_eq!(outcome, Outcome::Failed);
    assert!(reason.contains("line 1"), "{reason}");
    no_gate_ran(&ran_a);

    let own = format!(
        "echo '{}'",
        json!({"finished": {"outcome": "OUTCOME_COMPLETED"}})
    );
    let ran_b = ran("agent-own-kind", |_| {}, &own, &[]);
    let (outcome, reason) = finished(&ran_b.events());
    assert_eq!(outcome, Outcome::Failed);
    assert!(reason.contains("finished"), "{reason}");
    assert_eq!(
        kinds(&ran_b.events())
            .iter()
            .filter(|k| **k == "finished")
            .count(),
        1,
        "the agent wrote a finished event into the stream"
    );
}

#[test]
fn a_workload_with_no_end_is_refused_and_nothing_is_created() {
    for (name, edit) in [
        (
            "no-timeout",
            (|w: &mut Value| {
                w["limits"]
                    .as_object_mut()
                    .expect("limits")
                    .remove("timeout");
            }) as fn(&mut Value),
        ),
        ("no-limits", |w| {
            w.as_object_mut().expect("a workload").remove("limits");
        }),
        ("zero-timeout", |w| w["limits"]["timeout"] = json!("0s")),
        ("no-budget", |w| {
            w["limits"]
                .as_object_mut()
                .expect("limits")
                .remove("budget");
        }),
        ("zero-budget", |w| {
            w["limits"]["budget"]["amount"] = json!(0);
        }),
        ("no-budget-unit", |w| {
            w["limits"]["budget"]
                .as_object_mut()
                .expect("budget")
                .remove("unit");
        }),
    ] {
        let ran = ran(&format!("agent-end-{name}"), edit, &say("x"), &[]);
        assert_eq!(ran.code(), 1, "{name}: {}", ran.stderr());
        assert_eq!(ran.output.stdout, b"", "{name}: events were written");
        assert!(
            !ran.scratch.path("work").exists(),
            "{name}: a workspace was created"
        );
    }
}

#[test]
fn running_with_no_agent_selected_is_refused() {
    let scratch = Scratch::new("agent-none");
    let (_, commit) = source(&scratch, &manifest(&[]));

    // A runtime with no adapter, so that the default is not a real agent.
    let mut other = workload(&commit);
    other["runtime"]["kind"] = json!("KIND_PI");
    let ran = run_with(scratch, &other, None, &[]);

    assert_eq!(ran.code(), 1, "{}", ran.stderr());
    assert!(ran.stderr().contains("agent"), "{}", ran.stderr());
    assert_eq!(ran.output.stdout, b"");
}

#[test]
fn a_running_agent_can_reach_the_clock_and_is_told_how_long_is_left() {
    let ran = ran(
        "agent-clock",
        |w| w["limits"]["timeout"] = json!("600s"),
        "sh \"$PWD.time-left\" > told-start; echo done",
        &[],
    );
    let start = std::fs::read_to_string(workspace_of(&ran).join("told-start"))
        .expect("what the agent was told");
    assert!(
        start.contains("10 minute(s) left of 10 minute(s)"),
        "{start}"
    );
    assert!(!start.contains("Half"), "{start}");
}

#[test]
fn a_running_agent_is_told_at_half_and_at_three_quarters_and_to_stop_verifying() {
    // The agent asks at instants set ahead of the real clock, so nothing waits: with 600 seconds,
    // 300 ahead is half and 450 ahead is three quarters.
    let ran = ran(
        "agent-clock-notices",
        |w| w["limits"]["timeout"] = json!("600s"),
        "TIME_LEFT_NOW=$(( $(date +%s) + 300 )) sh \"$PWD.time-left\" > told-half; \
         TIME_LEFT_NOW=$(( $(date +%s) + 450 )) sh \"$PWD.time-left\" > told-late; echo done",
        &[],
    );
    let dir = workspace_of(&ran);
    let half = std::fs::read_to_string(dir.join("told-half")).expect("half");
    assert!(half.contains("Half of your time"), "{half}");
    assert!(!half.contains("Stop verifying"), "{half}");
    let late = std::fs::read_to_string(dir.join("told-late")).expect("late");
    assert!(late.contains("Stop verifying"), "{late}");
}

#[test]
fn a_run_stopped_at_its_time_keeps_what_the_agent_had_changed() {
    let ran = ran(
        "agent-timeout-keeps",
        |w| w["limits"]["timeout"] = json!("1s"),
        "echo changed > edited.txt; sleep 60",
        &[],
    );
    assert_eq!(ran.record().outcome, Outcome::TimedOut as i32);
    let kept = std::fs::read_to_string(workspace_of(&ran).join("edited.txt")).expect("kept");
    assert_eq!(kept.trim(), "changed");
}

/// A line of shell that prints the agent asking for a command.
fn call(id: &str, command: &str) -> String {
    format!(
        "echo '{}'",
        json!({"toolCall": {"id": id, "name": "Bash", "input": {"command": command}}})
    )
}

/// A line of shell that prints what came back for a call.
fn result(id: &str) -> String {
    format!(
        "echo '{}'",
        json!({"toolResult": {"callId": id, "output": "ok", "isError": false}})
    )
}

const WAIT_LOOP: &str = "until test -f ready; do sleep 1; done";

#[test]
fn a_wait_loop_is_reported_as_waiting_and_names_its_command() {
    let script = format!(
        "{}; sleep 2; {}; {}",
        call("w1", WAIT_LOOP),
        result("w1"),
        say("done")
    );
    let ran = ran("agent-wait-loop", |_| {}, &script, &[]);

    let spent = ran
        .record()
        .time_spent
        .expect("the record says where time went");
    let waiting = spent
        .by_kind
        .iter()
        .find(|k| k.kind == "waiting")
        .expect("waiting is listed");
    assert!(waiting.ms >= 1_500, "{spent:?}");
    assert_eq!(spent.longest[0].command, WAIT_LOOP, "{spent:?}");
    assert!(spent.unreturned.is_empty(), "{spent:?}");
}

#[test]
fn a_call_that_never_returned_is_listed_and_the_timeout_names_the_step() {
    let script = format!("{}; sleep 60", call("n1", "sleep 3000"));
    let ran = ran(
        "agent-never-returned",
        |w| w["limits"]["timeout"] = json!("2s"),
        &script,
        &[],
    );

    let (outcome, reason) = finished(&ran.events());
    assert_eq!(outcome, Outcome::TimedOut);
    assert!(reason.contains("sleep 3000"), "{reason}");
    assert!(reason.contains("ran for 2s"), "{reason}");
    let spent = ran
        .record()
        .time_spent
        .expect("the record says where time went");
    assert_eq!(spent.unreturned.len(), 1, "{spent:?}");
    assert_eq!(spent.unreturned[0].command, "sleep 3000");
}

#[test]
fn a_command_run_more_than_twice_is_listed() {
    let mut steps: Vec<String> = (0..3)
        .flat_map(|n| {
            [
                call(&format!("r{n}"), "mix test"),
                "sleep 1".to_owned(),
                result(&format!("r{n}")),
            ]
        })
        .collect();
    steps.extend([call("o", "ls"), result("o"), say("done")]);
    let script = steps.join("; ");
    let ran = ran("agent-repeats", |_| {}, &script, &[]);

    let spent = ran.record().time_spent.expect("time spent");
    assert_eq!(spent.repeated_commands.len(), 1, "{spent:?}");
    assert_eq!(spent.repeated_commands[0].command, "mix test");
    assert_eq!(spent.repeated_commands[0].times, 3);
    assert!(spent.by_kind.iter().any(|k| k.kind == "tests"), "{spent:?}");
}

/// The line Claude Code prints when the account's usage limit refuses a request.
fn refused_by_the_limit(resets_at: Option<i64>) -> String {
    let mut info = json!({"status": "rejected", "rateLimitType": "five_hour"});
    if let Some(at) = resets_at {
        info["resetsAt"] = json!(at);
    }
    format!(
        "echo '{}'",
        json!({"type": "rate_limit_event", "rate_limit_info": info})
    )
}

fn finished_event(ran: &Ran) -> contracts::v1alpha1::Finished {
    ran.events()
        .iter()
        .find_map(|event| match &event.kind {
            Some(Kind::Finished(finished)) => Some(finished.clone()),
            _ => None,
        })
        .expect("a finished event")
}

#[test]
fn a_run_the_usage_limit_stopped_ends_limited_and_says_when_it_resets() {
    let script = format!("{}; exit 1", refused_by_the_limit(Some(4_102_444_800)));

    let ran = ran("limited", |_| {}, &script, &[]);

    let finished = finished_event(&ran);
    assert_eq!(finished.outcome, Outcome::Limited as i32, "{finished:?}");
    assert_eq!(
        finished.resets_at.map(|at| at.seconds),
        Some(4_102_444_800),
        "the reset the runtime gave"
    );
    assert!(
        finished.reason.contains("usage limit"),
        "{}",
        finished.reason
    );
    assert!(
        finished.reason.contains("2100-01-01"),
        "the reason says when: {}",
        finished.reason
    );
}

#[test]
fn a_run_that_completed_after_a_refused_request_is_completed() {
    let script = format!(
        "{}; echo change > changed.txt; {}",
        refused_by_the_limit(Some(4_102_444_800)),
        say("done")
    );

    let ran = ran("limited-then-fine", |_| {}, &script, &[]);

    assert_eq!(finished_event(&ran).outcome, Outcome::Completed as i32);
}
