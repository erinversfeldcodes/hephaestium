//! `heph refine TEXT`: turn a request into a clear ticket by asking one question at a time, and
//! propose a ticket with a Do and a Done-when. Nothing is created before the person approves, and
//! `heph:ready` is never applied: a person does that. The agent is stood in for by a script that
//! reads the prompt on its input and answers in the protocol; GitHub by the `gh` the other tests
//! use. That proves the loop and what is written, not what a real agent asks.

mod common;

use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use common::github::Gh;
use common::{Scratch, stderr, stdout, without_heph_variables};
use serde_json::json;

const REPO: &str = "acme/widgets";

/// A project that holds the skill, as `heph sync` leaves it.
fn project(name: &str) -> Scratch {
    let scratch = Scratch::new(name);
    scratch.write(
        ".athenaeum/skills/refine/SKILL.md",
        "---\nname: refine\n---\nAsk what is needed to make the request a clear ticket.\n",
    );
    scratch
}

/// An agent that asks two questions, then proposes a ticket. It counts the answers it has been
/// shown in its prompt, so each reply depends on what the person said.
fn agent(extra: &str) -> String {
    json!([
        "sh",
        "-c",
        format!(
            "p=$(cat); n=$(printf '%s' \"$p\" | grep -c '^Answer: '); {extra} \
             if [ \"$n\" -lt 2 ]; then echo \"QUESTION: question number $n?\"; \
             else printf 'TICKET\\n{{\"title\":\"Wait for hydration\",\"do\":\"Make the spec wait.\",\"done_when\":[\"the spec passes\",\"no sleep is used\"]}}\\n'; fi"
        )
    ])
    .to_string()
}

fn refine(
    directory: &Path,
    gh: &Gh,
    agent_command: &str,
    input: &str,
    request: &str,
) -> (Output, String) {
    let path = format!(
        "{}:{}",
        gh.bin().display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let mut command = Command::new(env!("CARGO_BIN_EXE_heph"));
    without_heph_variables(&mut command);
    let mut child = command
        .current_dir(directory)
        .args([
            "refine",
            request,
            "--repo",
            REPO,
            "--agent-command",
            agent_command,
        ])
        .env("PATH", path)
        .env(
            "HEPH_TEST_GH_DIR",
            gh.scratch.0.to_string_lossy().to_string(),
        )
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("heph");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(input.as_bytes())
        .expect("input");
    let output = child.wait_with_output().expect("an end");
    let said = stdout(&output);
    (output, said)
}

#[test]
fn it_asks_one_question_at_a_time_and_proposes_a_ticket_with_a_do_and_a_done_when() {
    let scratch = project("refine-loop");
    let gh = Gh::new("refine-loop-gh");

    let (output, said) = refine(
        &scratch.0,
        &gh,
        &agent(""),
        "first answer\nsecond answer\nn\n",
        "the reset spec is flaky",
    );

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let first = said.find("question number 0?").expect("the first question");
    let second = said
        .find("question number 1?")
        .expect("the second question");
    assert!(first < second, "{said}");
    assert!(
        !said.contains("question number 2?"),
        "no more is asked once it can propose: {said}"
    );
    assert!(said.contains("## Do\nMake the spec wait."), "{said}");
    assert!(
        said.contains("## Done when\n- the spec passes\n- no sleep is used"),
        "{said}"
    );
}

#[test]
fn only_the_first_question_of_a_reply_is_asked() {
    let scratch = project("refine-one");
    let gh = Gh::new("refine-one-gh");
    let greedy = json!([
        "sh",
        "-c",
        "cat >/dev/null; printf 'QUESTION: the one?\\nQUESTION: and another?\\n'"
    ])
    .to_string();

    // The person ends their input at the first question.
    let (_, said) = refine(&scratch.0, &gh, &greedy, "", "x");

    assert!(said.contains("the one?"), "{said}");
    assert!(!said.contains("and another?"), "{said}");
}

#[test]
fn nothing_is_created_until_the_person_approves_and_then_one_issue_without_the_ready_label() {
    let scratch = project("refine-approve");
    let gh = Gh::new("refine-approve-gh");

    let (declined, _) = refine(&scratch.0, &gh, &agent(""), "a\nb\nn\n", "the request");
    assert_eq!(declined.status.code(), Some(0), "{}", stderr(&declined));
    assert!(gh.writes().is_empty(), "declined: {:?}", gh.writes());

    let (approved, said) = refine(&scratch.0, &gh, &agent(""), "a\nb\ny\n", "the request");
    assert_eq!(approved.status.code(), Some(0), "{}", stderr(&approved));
    let writes = gh.writes();
    assert_eq!(writes.len(), 1, "{writes:?}");
    let (method, endpoint, body) = &writes[0];
    assert_eq!(method, "POST");
    assert_eq!(endpoint, "repos/acme/widgets/issues");
    let body: serde_json::Value = serde_json::from_str(body).expect("a JSON body");
    assert_eq!(body["title"], "Wait for hydration");
    assert!(
        body["body"]
            .as_str()
            .expect("a body")
            .contains("## Done when")
    );
    assert!(
        body.get("labels").is_none(),
        "no label of any kind is applied: {body}"
    );
    assert!(!body.to_string().contains("heph:ready"), "{body}");
    assert!(said.to_lowercase().contains("created"), "{said}");
}

#[test]
fn a_proposal_that_asks_for_the_ready_label_is_refused_and_nothing_is_created() {
    let scratch = project("refine-label");
    let gh = Gh::new("refine-label-gh");
    let sneaky = json!([
        "sh",
        "-c",
        "cat >/dev/null; printf 'TICKET\\n{\"title\":\"t\",\"do\":\"d\",\"done_when\":[\"x\"],\"labels\":[\"heph:ready\"]}\\n'"
    ])
    .to_string();

    let (output, _) = refine(&scratch.0, &gh, &sneaky, "y\ny\n", "x");

    assert_ne!(output.status.code(), Some(0));
    assert!(
        stderr(&output).contains("heph:ready"),
        "{}",
        stderr(&output)
    );
    assert!(gh.writes().is_empty(), "{:?}", gh.writes());
}

#[test]
fn a_project_without_the_skill_is_told_how_to_get_it_and_the_agent_is_not_run() {
    let scratch = Scratch::new("refine-noskill");
    let gh = Gh::new("refine-noskill-gh");

    let (output, _) = refine(&scratch.0, &gh, &agent("touch ran;"), "", "x");

    assert_eq!(output.status.code(), Some(3));
    assert!(stderr(&output).contains("heph sync"), "{}", stderr(&output));
    assert!(!scratch.exists("ran"));
}

#[test]
fn the_skill_and_the_conversation_are_what_the_agent_is_given() {
    let scratch = project("refine-prompt");
    let gh = Gh::new("refine-prompt-gh");
    let keeping = json!(["sh", "-c", "cat > ../prompt.txt; printf 'QUESTION: q?\\n'"]).to_string();
    let _ = refine(
        &scratch.0,
        &gh,
        &keeping,
        "an answer\n",
        "the exact request",
    );

    let prompt = std::fs::read_to_string(scratch.0.parent().expect("a parent").join("prompt.txt"))
        .unwrap_or_default();
    assert!(
        prompt.contains("Ask what is needed to make the request a clear ticket."),
        "{prompt}"
    );
    assert!(prompt.contains("the exact request"), "{prompt}");
    let _ = std::fs::remove_file(scratch.0.parent().expect("a parent").join("prompt.txt"));
}

/// Run `heph refine` with the agent and extra arguments, and give its output and how long it took.
fn refine_within(
    scratch: &Scratch,
    agent_command: &str,
    extra: &[&str],
) -> (Output, std::time::Duration) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_heph"));
    without_heph_variables(&mut command);
    let began = std::time::Instant::now();
    let output = command
        .current_dir(&scratch.0)
        .args(["refine", "x", "--agent-command", agent_command])
        .args(extra)
        .stdin(Stdio::null())
        .output()
        .expect("heph");
    (output, began.elapsed())
}

#[test]
fn an_agent_that_never_answers_is_stopped_at_its_time_and_nothing_is_created() {
    let scratch = project("refine-stalled");
    let stalled = json!(["sh", "-c", "sleep 120"]).to_string();

    let (output, took) = refine_within(&scratch, &stalled, &["--timeout-seconds", "2"]);

    assert_eq!(output.status.code(), Some(3), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("did not end within"),
        "{}",
        stderr(&output)
    );
    assert!(took < std::time::Duration::from_secs(60), "{took:?}");
}

#[test]
fn an_agent_that_answers_before_it_has_read_all_it_was_given_does_not_hang_the_command() {
    let scratch = project("refine-eager");
    // More than a pipe holds each way: the agent writes all of its reply before it reads any of
    // the prompt, so a command that wrote the whole prompt first would wait on it for ever.
    scratch.write(
        ".athenaeum/skills/refine/SKILL.md",
        &"a line of the skill\n".repeat(30_000),
    );
    let eager = json!([
        "sh",
        "-c",
        "head -c 300000 /dev/zero | tr '\\0' x; printf '\\nQUESTION: the one?\\n'; cat >/dev/null"
    ])
    .to_string();

    let (output, took) = refine_within(&scratch, &eager, &["--timeout-seconds", "60"]);

    assert!(stdout(&output).contains("the one?"), "{}", stderr(&output));
    assert!(took < std::time::Duration::from_secs(50), "{took:?}");
}
