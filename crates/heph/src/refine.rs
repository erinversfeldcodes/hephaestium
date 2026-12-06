//! `heph refine TEXT`: turn a request into a clear ticket by asking one question at a time.
//!
//! The skill is the project's own copy of Athenaeum's `refine`, put there by `heph sync`. An agent
//! is asked, each time, for either one question or a proposed ticket; the person answers on the
//! terminal, and when a ticket is proposed they are shown it and asked. Nothing is created before
//! they say yes, and the ticket is created with no label at all: `heph:ready` is what starts work
//! on it, and only a person gives it.

use std::fmt::Write as _;
use std::io::{BufRead, Write};
use std::path::Path;
use std::process::{Command, ExitCode};
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::{github, process};

/// The most questions a refinement asks before it is given up.
const MOST_QUESTIONS: usize = 12;
/// The label that starts work on a ticket, which this command never applies.
const READY_LABEL: &str = "heph:ready";
/// How long an agent has to answer once, when the person does not say.
const AGENT_SECONDS: u64 = 600;
/// Where a project keeps the skill.
const SKILL_PATH: &str = ".athenaeum/skills/refine/SKILL.md";

const USAGE: &str = "\
heph refine TEXT [--repo OWNER/NAME] [--root PATH] [--agent-command JSON] [--timeout-seconds N]
    Ask what is needed, one question at a time, to turn TEXT into a clear ticket with a Do and a
    Done-when, show it, and create it as an issue only if you say yes. The issue gets no label:
    you give heph:ready when you are satisfied. The skill is the project's copy (run heph sync).
    An agent that has not answered in --timeout-seconds (default 600) is stopped.
";

/// What an agent proposed.
#[derive(Debug, Deserialize)]
struct Proposed {
    title: String,
    #[serde(rename = "do")]
    action: String,
    done_when: Vec<String>,
    #[serde(default)]
    labels: Vec<String>,
}

/// What an agent said.
#[derive(Debug, PartialEq)]
enum Said {
    Question(String),
    Ticket(String),
}

struct Request {
    text: String,
    repo: Option<String>,
    root: String,
    agent: Vec<String>,
    timeout: Duration,
}

fn parse(arguments: &[&str]) -> Option<Request> {
    let mut words = Vec::new();
    let mut repo = None;
    let mut root = ".".to_owned();
    let mut agent = vec!["claude".to_owned(), "-p".to_owned()];
    let mut seconds = AGENT_SECONDS;
    let mut rest = arguments.iter();
    while let Some(argument) = rest.next() {
        match *argument {
            "--repo" => repo = Some((*rest.next()?).to_owned()),
            "--root" => (*rest.next()?).clone_into(&mut root),
            "--agent-command" => {
                agent = serde_json::from_str::<Vec<String>>(rest.next()?)
                    .ok()
                    .filter(|command| !command.is_empty())?;
            }
            "--timeout-seconds" => seconds = rest.next()?.parse().ok().filter(|n| *n > 0)?,
            flag if flag.starts_with("--") => return None,
            word => words.push(word),
        }
    }
    let text = words.join(" ");
    (!text.trim().is_empty()).then_some(Request {
        text,
        repo,
        root,
        agent,
        timeout: Duration::from_secs(seconds),
    })
}

/// Run `heph refine` on the process's own terminal.
#[must_use]
pub fn run(arguments: &[&str]) -> ExitCode {
    let Some(request) = parse(arguments) else {
        eprint!("heph: expected a request to refine\n\n{USAGE}");
        return ExitCode::from(2);
    };
    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    let mut out = std::io::stdout();
    match converse(&request, &mut input, &mut out) {
        Ok(()) => ExitCode::SUCCESS,
        Err(reason) => {
            eprintln!("heph: {reason}");
            ExitCode::from(3)
        }
    }
}

fn converse(
    request: &Request,
    input: &mut impl BufRead,
    out: &mut impl Write,
) -> Result<(), String> {
    let root = Path::new(&request.root);
    let skill = std::fs::read_to_string(root.join(SKILL_PATH)).map_err(|_| {
        format!(
            "this project has no {SKILL_PATH}: run `heph sync` with an Athenaeum release that has the refine skill"
        )
    })?;
    let mut exchanges: Vec<(String, String)> = Vec::new();
    for _ in 0..=MOST_QUESTIONS {
        match ask_agent(request, root, &skill, &exchanges)? {
            Said::Question(question) => {
                if exchanges.len() >= MOST_QUESTIONS {
                    return Err(format!(
                        "{MOST_QUESTIONS} questions were asked and there is still no ticket; nothing was created"
                    ));
                }
                writeln!(out, "\n{question}").map_err(io)?;
                write!(out, "> ").map_err(io)?;
                out.flush().map_err(io)?;
                let mut answer = String::new();
                if input.read_line(&mut answer).map_err(io)? == 0 {
                    writeln!(out, "\nNo answer: stopping. Nothing was created.").map_err(io)?;
                    return Ok(());
                }
                exchanges.push((question, answer.trim().to_owned()));
            }
            Said::Ticket(text) => return propose(request, &text, input, out),
        }
    }
    Err("the agent never proposed a ticket; nothing was created".to_owned())
}

#[allow(clippy::needless_pass_by_value, reason = "used as map_err's function")]
fn io(error: std::io::Error) -> String {
    format!("the terminal could not be used: {error}")
}

/// Show a proposed ticket and create it if the person says yes.
fn propose(
    request: &Request,
    text: &str,
    input: &mut impl BufRead,
    out: &mut impl Write,
) -> Result<(), String> {
    let proposed: Proposed = serde_json::from_str(text.trim())
        .map_err(|e| format!("the agent's ticket could not be read ({e}); nothing was created"))?;
    if proposed.labels.iter().any(|label| label == READY_LABEL) {
        return Err(format!(
            "the proposed ticket asked for {READY_LABEL}, which only a person gives; nothing was created"
        ));
    }
    let done: Vec<&str> = proposed
        .done_when
        .iter()
        .map(|item| item.trim())
        .filter(|item| !item.is_empty())
        .collect();
    if proposed.title.trim().is_empty() || proposed.action.trim().is_empty() || done.is_empty() {
        return Err(
            "the proposed ticket lacks a title, a Do or a Done-when; nothing was created"
                .to_owned(),
        );
    }
    let body = format!(
        "## Do\n{}\n\n## Done when\n{}\n",
        proposed.action.trim(),
        done.iter()
            .map(|item| format!("- {item}"))
            .collect::<Vec<_>>()
            .join("\n")
    );
    writeln!(
        out,
        "\nProposed ticket: {}\n\n{body}",
        proposed.title.trim()
    )
    .map_err(io)?;
    write!(out, "Create this ticket? [y/N] ").map_err(io)?;
    out.flush().map_err(io)?;
    let mut reply = String::new();
    input.read_line(&mut reply).map_err(io)?;
    if !matches!(reply.trim().to_lowercase().as_str(), "y" | "yes") {
        writeln!(out, "\nNot created.").map_err(io)?;
        return Ok(());
    }
    let repository = github::repository_of(Path::new(&request.root), request.repo.as_deref())
        .map_err(|e| e.to_string())?;
    // The issue is made with a title and a body and nothing else: no label, so nothing starts.
    let created = github::write_returning(
        "POST",
        &format!("repos/{repository}/issues"),
        Some(&json!({ "title": proposed.title.trim(), "body": body })),
    )
    .map_err(|e| e.to_string())?
    .map_err(|e| format!("GitHub refused the ticket: {e}"))?;
    match created.get("html_url").and_then(Value::as_str) {
        Some(url) => writeln!(out, "\nCreated {url}"),
        None => writeln!(out, "\nCreated."),
    }
    .map_err(io)?;
    writeln!(
        out,
        "It has no {READY_LABEL} label: give it when you are satisfied with the ticket."
    )
    .map_err(io)
}

/// Ask the agent for the next question or the proposed ticket, as the skill and the conversation
/// so far give them.
fn ask_agent(
    request: &Request,
    root: &Path,
    skill: &str,
    exchanges: &[(String, String)],
) -> Result<Said, String> {
    let text = &request.text;
    let mut prompt = format!(
        "{skill}\n\n---\n\nThe request to refine, as the person wrote it:\n\n{text}\n\n"
    );
    if !exchanges.is_empty() {
        prompt.push_str("What has been asked and answered so far:\n\n");
        for (question, answer) in exchanges {
            let _ = write!(prompt, "Question: {question}\nAnswer: {answer}\n\n");
        }
    }
    prompt.push_str(
        "Reply in exactly one of two forms and nothing else. To ask what you still need, one question only: a single line `QUESTION: <the question>`. When you can write the ticket: a line `TICKET`, then one line of JSON with `title`, `do` and `done_when` (a list). Do not propose labels.\n",
    );
    let (program, arguments) = request.agent.split_first().ok_or("no agent command")?;
    // The prompt goes in and the reply comes out on threads of their own, so that an agent which
    // reads nothing, or says nothing, cannot hold this one past the time it was given.
    let output = process::run_capture(
        Command::new(program).args(arguments).current_dir(root),
        &prompt,
        request.timeout,
    )
    .map_err(|e| format!("the agent could not be run: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "the agent failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    read_reply(&String::from_utf8_lossy(&output.stdout))
}

/// What a reply says: the first question, or the ticket that follows a `TICKET` line.
fn read_reply(reply: &str) -> Result<Said, String> {
    let mut lines = reply.lines();
    while let Some(line) = lines.next() {
        let line = line.trim();
        if let Some(question) = line.strip_prefix("QUESTION:") {
            let question = question.trim();
            if !question.is_empty() {
                // One at a time: any later question in the same reply is not asked.
                return Ok(Said::Question(question.to_owned()));
            }
        } else if line == "TICKET" {
            return Ok(Said::Ticket(lines.collect::<Vec<_>>().join("\n")));
        }
    }
    Err("the agent said neither a question nor a ticket; nothing was created".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_is_its_first_question_or_the_ticket_after_its_line() {
        assert_eq!(
            read_reply("QUESTION: a?\nQUESTION: b?\n"),
            Ok(Said::Question("a?".to_owned()))
        );
        assert_eq!(
            read_reply("thinking\nTICKET\n{\"x\":1}\n"),
            Ok(Said::Ticket("{\"x\":1}".to_owned()))
        );
        assert!(read_reply("nothing useful").is_err());
    }
}
