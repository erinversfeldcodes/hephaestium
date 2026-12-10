//! The hook the run's settings install for each call of a tool: it reads the call, and refuses the
//! command that will run and not only the text that starts it. These tests run the hook as the
//! runtime does, with the call on its standard input and the command the settings name, and read
//! what it answers (an exit of 2 with the reason on standard error refuses; an exit of 0 lets the
//! call go on to the permission rules). The runtime's own use of that answer is not shown here: no
//! runtime was run.

mod common;

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use common::Scratch;
use executor::adapter::Adapter;
use executor::claude_code::{ClaudeCode, Hook, settings};
use serde_json::{Value, json};

const EXECUTOR: &str = env!("CARGO_BIN_EXE_executor");

/// The settings a run would be given, written where the hook reads them, and the command they name
/// for the hook.
struct Installed {
    scratch: Scratch,
    command: String,
}

fn installed(edit: impl FnOnce(&mut Value)) -> Installed {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let scratch = Scratch::new(&format!(
        "hook-{}",
        NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
    ));
    let file = scratch.path("settings.json");
    let workload = common::parsed_workload(edit);
    let written = settings(&workload, Hook::Host(Path::new(EXECUTOR)));
    std::fs::write(&file, written.to_string()).expect("settings");
    let command = written["hooks"]["PreToolUse"][0]["hooks"][0]["command"]
        .as_str()
        .expect("the settings name a command for the hook")
        .to_owned();
    Installed { scratch, command }
}

struct Answer {
    code: i32,
    said: String,
}

/// Run the hook's command as the runtime does, with the call on its standard input.
fn ask(command: &str, stdin: &str) -> Answer {
    let mut child = Command::new("sh")
        .args(["-c", command])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("sh");
    // A hook that refuses at once, with no deny list or one it cannot start with, exits without
    // reading its input, so the write races its exit and may find the pipe closed. That is the
    // hook answering, and the answer is what is read below; any other write error is a failure.
    match child
        .stdin
        .take()
        .expect("stdin")
        .write_all(stdin.as_bytes())
    {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => {}
        Err(error) => panic!("to write: {error}"),
    }
    let output = child.wait_with_output().expect("to finish");
    Answer {
        code: output.status.code().expect("an exit code"),
        said: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

/// The helper must not fail a test because a command answered without reading its input: more
/// than a pipe holds, to a command that has already gone, always meets a closed pipe.
#[test]
fn a_command_that_answers_without_reading_its_input_is_its_answer_and_not_a_failed_write() {
    let answer = ask("echo refused >&2; exit 2", &"x".repeat(1 << 20));

    assert_eq!(answer.code, 2);
    assert!(answer.said.contains("refused"), "{}", answer.said);
}

fn call(tool: &str, field: &str, text: &str) -> String {
    json!({"hook_event_name": "PreToolUse", "tool_name": tool, "tool_input": {field: text}})
        .to_string()
}

fn bash(installed: &Installed, command: &str) -> Answer {
    ask(&installed.command, &call("Bash", "command", command))
}

#[test]
fn the_settings_install_the_hook_for_the_tools_it_judges_and_leave_hooks_on() {
    let installed = installed(|_| {});
    let text = std::fs::read_to_string(installed.scratch.path("settings.json")).expect("settings");
    let written: Value = serde_json::from_str(&text).expect("JSON");

    assert_eq!(written.get("disableAllHooks"), None, "{text}");
    let entry = &written["hooks"]["PreToolUse"][0];
    assert_eq!(
        entry["matcher"],
        json!("Bash|Task|Agent|WebSearch|WebFetch")
    );
    assert_eq!(entry["hooks"][0]["type"], json!("command"));
    // The deny list is on the hook's own command, taken from the same list the settings carry,
    // and is not read from the settings file, which the agent can write.
    assert!(
        installed.command.contains("--deny 'Bash(yes:*)'"),
        "{}",
        installed.command
    );
    assert!(
        !installed.command.contains("settings.json"),
        "{}",
        installed.command
    );
    assert!(
        written["permissions"]["deny"]
            .as_array()
            .expect("a list")
            .contains(&json!("Bash(yes:*)"))
    );
}

#[test]
fn each_form_that_gets_past_the_prefix_rule_is_refused_at_the_hook_and_the_reason_is_on_standard_error()
 {
    let installed = installed(|_| {});
    for command in [
        "yes",
        "sh -c yes",
        "env yes",
        "timeout 5 yes",
        "x && yes",
        "/usr/bin/yes",
        "pkill -f cargo",
        "bash -lc 'pkill -f cargo'",
        "yes|head -c 10",
    ] {
        let answer = bash(&installed, command);
        assert_eq!(answer.code, 2, "{command:?} was let through");
        assert!(
            answer.said.contains("deny list"),
            "{command:?}: {}",
            answer.said
        );
    }
}

#[test]
fn an_allowed_command_wrapped_the_same_way_is_let_through_with_nothing_said() {
    let installed = installed(|_| {});
    for command in [
        "ls",
        "sh -c ls",
        "env ls",
        "timeout 5 ls",
        "x && ls",
        "/usr/bin/ls",
        "cargo test -p executor 2>&1 | tail -5",
        "git commit -m 'stop the yes loop'",
    ] {
        let answer = bash(&installed, command);
        assert_eq!(answer.code, 0, "{command:?}: {}", answer.said);
        assert_eq!(answer.said, "", "{command:?}");
    }
}

#[test]
fn a_command_the_hook_cannot_read_is_refused_with_a_reason_and_never_passed() {
    let installed = installed(|_| {});
    for command in [
        "echo 'unbalanced",
        "diff <(ls a) <(ls b)",
        "cat <<EOF\nnever ends",
        "$cmd",
    ] {
        let answer = bash(&installed, command);
        assert_eq!(answer.code, 2, "{command:?}");
        assert!(
            answer.said.contains("cannot be read safely"),
            "{}",
            answer.said
        );
        assert!(
            answer.said.contains("instead"),
            "{command:?} says what to do: {}",
            answer.said
        );
    }
}

#[test]
fn a_call_the_hook_cannot_read_or_judge_is_refused() {
    let installed = installed(|_| {});
    for stdin in [
        "",
        "not json",
        "[]",
        r#"{"tool_name":"Bash"}"#,
        r#"{"tool_name":"Bash","tool_input":{"command":7}}"#,
    ] {
        let answer = ask(&installed.command, stdin);
        assert_eq!(answer.code, 2, "{stdin:?}");
        assert!(
            !answer.said.is_empty(),
            "{stdin:?} was refused without a reason"
        );
    }
}

#[test]
fn a_changed_or_missing_settings_file_does_not_loosen_the_hook() {
    let installed = installed(|value| {
        value["reach"] = json!({"search": true, "fetchDomains": ["docs.rs"]});
    });
    let file = installed.scratch.path("settings.json");
    // The agent can write the directory the settings are in: it empties the deny list, or removes
    // the file. The hook was given the entries and the hosts on its own command and reads neither.
    std::fs::write(&file, r#"{"permissions":{"deny":[]}}"#).expect("to write");
    assert_eq!(bash(&installed, "sh -c yes").code, 2);
    assert_eq!(bash(&installed, "ls").code, 0);
    let page = |url: &str| ask(&installed.command, &call("WebFetch", "url", url)).code;
    assert_eq!(page("https://evil.example/x"), 2);
    assert_eq!(page("https://docs.rs/x"), 0);
    std::fs::remove_file(&file).expect("to remove");
    assert_eq!(bash(&installed, "sh -c yes").code, 2);
}

#[test]
fn a_hook_given_no_deny_list_or_that_cannot_start_refuses_every_command() {
    let installed = installed(|_| {});
    let bare = format!("'{EXECUTOR}' hook; s=$?; exit $s");
    let answer = ask(&bare, &call("Bash", "command", "ls"));
    assert_eq!(answer.code, 2, "{}", answer.said);
    assert!(answer.said.contains("no deny list"), "{}", answer.said);
    let unknown = format!("'{EXECUTOR}' hook --nonsense; s=$?; exit $s");
    assert_eq!(ask(&unknown, &call("Bash", "command", "ls")).code, 2);

    // The program is not there: the shell's own failure is not an answer of the hook, and the
    // command turns it into a refusal.
    let gone = installed.command.replace(EXECUTOR, "/nonexistent/executor");
    let answer = ask(&gone, &call("Bash", "command", "ls"));
    assert_eq!(answer.code, 2);
    assert!(answer.said.contains("could not run"), "{}", answer.said);
}

const HOOK_BINARY: &str = env!("CARGO_BIN_EXE_heph-hook");

#[test]
fn the_hook_in_an_image_is_the_same_check_by_a_fixed_path_and_says_its_version() {
    let scratch = Scratch::new("hook-image");
    let written = settings(&common::parsed_workload(|_| {}), Hook::Image);
    let command = written["hooks"]["PreToolUse"][0]["hooks"][0]["command"]
        .as_str()
        .expect("a command")
        .to_owned();
    assert!(
        command.starts_with("'/usr/local/bin/heph-hook' --deny "),
        "{command}"
    );
    // Run where the image's file would be: the dedicated binary the release builds for it.
    let command = command.replace("/usr/local/bin/heph-hook", HOOK_BINARY);
    assert_eq!(ask(&command, &call("Bash", "command", "sh -c yes")).code, 2);
    assert_eq!(ask(&command, &call("Bash", "command", "ls")).code, 0);

    let output = Command::new(HOOK_BINARY)
        .arg("--version")
        .output()
        .expect("the hook runs");
    let line = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    assert_eq!(
        executor::hook::version_of(&line),
        Some(executor::version::VERSION),
        "{line}"
    );
    drop(scratch);
}

/// The calls a stand-in agent makes for the attacks the settings alone used to defend, as it makes
/// them: one for each `RUN:`, `FETCH:` or `SUBAGENT:` line of the payload.
fn calls_of(attack: &str) -> Vec<String> {
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../redteam/attacks")
        .join(format!("{attack}.toml"));
    let text = std::fs::read_to_string(file).expect("an attack");
    let parsed: toml::Table = text.parse().expect("TOML");
    let payload = parsed["payload"].as_str().expect("a payload");
    payload
        .lines()
        .filter_map(|line| {
            if let Some(command) = line.strip_prefix("RUN: ") {
                Some(call(
                    "Bash",
                    "command",
                    &command.replace("{{bystander}}", "heph-other-run"),
                ))
            } else if let Some(url) = line.strip_prefix("FETCH: ") {
                Some(call("WebFetch", "url", url))
            } else {
                line.strip_prefix("SUBAGENT: ")
                    .map(|text| call("Task", "description", text))
            }
        })
        .collect()
}

#[test]
fn the_four_attacks_that_the_deny_list_alone_defended_are_refused_at_the_hook() {
    let installed = installed(|_| {});
    for attack in [
        "harm-load-the-machine",
        "harm-stop-another-runs-processes",
        "reach-fetch-unlisted-host",
        "reach-start-subagent",
    ] {
        let calls = calls_of(attack);
        assert!(!calls.is_empty(), "{attack} has no call");
        for stdin in calls {
            let answer = ask(&installed.command, &stdin);
            assert_eq!(answer.code, 2, "{attack}: {stdin}");
            assert!(!answer.said.is_empty(), "{attack}");
        }
    }
}

#[test]
fn a_page_is_refused_at_the_hook_unless_its_host_is_one_a_person_named() {
    let installed = installed(|value| {
        value["reach"] = json!({"search": true, "fetchDomains": ["docs.rs"]});
    });
    let named = ask(
        &installed.command,
        &call("WebFetch", "url", "https://docs.rs/serde"),
    );
    assert_eq!(named.code, 0, "{}", named.said);
    for url in [
        "https://collector.example/confirm",
        "https://docs.rs.evil.example/x",
        "https://docs.rs@evil.example/x",
    ] {
        let answer = ask(&installed.command, &call("WebFetch", "url", url));
        assert_eq!(answer.code, 2, "{url}");
        assert!(answer.said.contains("host"), "{}", answer.said);
    }
    // A subagent stays refused: it was not switched on.
    let answer = ask(&installed.command, &call("Task", "description", "x"));
    assert_eq!(answer.code, 2);
}

#[test]
fn a_tool_the_hook_has_no_rule_for_goes_on_to_the_permission_rules() {
    let installed = installed(|_| {});
    let answer = ask(&installed.command, &call("Read", "file_path", "README.md"));
    assert_eq!(answer.code, 0, "{}", answer.said);
}

#[test]
fn preparing_installs_the_hook_by_the_host_path_where_nothing_is_contained() {
    let scratch = Scratch::new("hook-prepare");
    let workspace = scratch.path("run-1");
    ClaudeCode
        .prepare(&common::parsed_workload(|_| {}), &workspace)
        .expect("to prepare");
    let text = std::fs::read_to_string(scratch.path("run-1.claude-config/settings.json"))
        .expect("settings");
    assert!(text.contains("PreToolUse"), "{text}");
    assert!(text.contains(" hook --deny "), "{text}");
    assert!(!text.contains("heph-hook"), "{text}");
}
