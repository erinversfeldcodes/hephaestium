//! `heph watch`: read a run's events from the control plane, as they come, until the run ends.
//!
//! It only reads, and it asks the control plane the same questions the dashboard's run page asks,
//! with the same limits on what it shows: what the agent said, the tools it called by name, the
//! gates, the lenses and the states, and never a tool's input or what it returned, the files
//! those quote, or the reason and question a finished run carries. The control plane sends the
//! events whole to whoever may read the run, so what is left out is left out here, from the
//! events as the page leaves it out.
//!
//! The events are read by asking for those after the last one seen, which are in order and are
//! each asked for once. Nothing is kept open, so there is nothing to resume: a command that is
//! stopped and started again begins from the first event.

use std::io::Write;
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use serde_json::{Map, Value};

use crate::args::Parsed;
use crate::github;
use crate::link::{Client, Failure};
use crate::worker;

const USAGE: &str = "\
heph watch TICKET|RUN --control-plane URL [--repo OWNER/NAME] [--json] [--interval-ms N]
    Follow a run's events, read-only, until the run ends: what the agent said, the tools it
    called, the gates, the lenses and the state changes, one line each. TICKET is an issue number
    and means that ticket's newest run, in --repo or the github.com origin of the current
    directory; RUN is a run's id. A run that has ended prints what it has and exits. --json
    prints each event as a line of JSON, with only the fields the run's page shows. Needs a
    device token (HEPH_WORKER_TOKEN, HEPH_WORKER_TOKEN_FILE, or ~/.config/hephaestium/worker-token)
    of a login the control plane allows. Exits 0 when the run ended, 1 when there is no such run
    or the token is not accepted, 2 on a usage error and 3 if it could not go on.
";

/// The most events asked for at once, which is the control plane's own limit.
const PAGE: usize = 500;

/// How often a run that is going is looked at, when nothing says.
const INTERVAL: Duration = Duration::from_secs(2);

/// How many answers in a row that settle nothing are waited out before it gives up.
const MOST_TROUBLE: u32 = 5;

/// The longest wait after trouble.
const LONGEST_WAIT: Duration = Duration::from_secs(30);

/// The states in which a run has not ended.
const GOING: [&str; 4] = ["queued", "preparing", "running", "gating"];

/// What was asked to be watched.
#[derive(Debug, PartialEq, Eq)]
enum Target {
    Run(String),
    Ticket(u64),
}

struct Request {
    target: Target,
    control_plane: String,
    repo: Option<String>,
    json: bool,
    interval: Duration,
}

/// Why watching stopped without the run ending.
enum Stop {
    /// The answer was no: there is no such run, or the token is not accepted.
    No(String),
    /// It could not go on.
    Could(String),
    /// What it was run with cannot be used.
    Usage(String),
    /// Nobody is reading what is printed any more.
    Closed,
}

fn parse(arguments: &[&str]) -> Result<Request, String> {
    let parsed = Parsed::read(
        arguments,
        &["control-plane", "repo", "interval-ms"],
        &["json"],
    )?;
    let [what] = parsed.positional.as_slice() else {
        return Err("name one ticket or run".to_owned());
    };
    let interval = match parsed.number::<u64>("interval-ms")? {
        Some(0) => return Err("--interval-ms must be more than 0".to_owned()),
        Some(millis) => Duration::from_millis(millis),
        None => INTERVAL,
    };
    Ok(Request {
        target: target(what)?,
        control_plane: parsed.required("control-plane")?.to_owned(),
        repo: parsed.one("repo").map(str::to_owned),
        json: parsed.has("json"),
        interval,
    })
}

fn target(text: &str) -> Result<Target, String> {
    if is_run_id(text) {
        return Ok(Target::Run(text.to_ascii_lowercase()));
    }
    match text.trim_start_matches('#').parse::<u64>() {
        Ok(number) if number > 0 => Ok(Target::Ticket(number)),
        _ => Err(format!("{text} is neither a ticket number nor a run's id")),
    }
}

/// Whether the text is a run's id: a UUID, which is all that is put in a path unchecked.
fn is_run_id(text: &str) -> bool {
    let groups: Vec<&str> = text.split('-').collect();
    groups.len() == 5
        && groups.iter().zip([8, 4, 4, 4, 12]).all(|(group, length)| {
            group.len() == length && group.chars().all(|c| c.is_ascii_hexdigit())
        })
}

/// Run `heph watch` on the process's own terminal.
#[must_use]
pub fn run(arguments: &[&str]) -> ExitCode {
    let request = match parse(arguments) {
        Ok(request) => request,
        Err(reason) => {
            eprint!("heph: watch: {reason}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let stdout = std::io::stdout();
    match watch(&request, &mut stdout.lock()) {
        Ok(()) | Err(Stop::Closed) => ExitCode::SUCCESS,
        Err(Stop::No(reason)) => {
            eprintln!("heph: watch: {reason}");
            ExitCode::from(1)
        }
        Err(Stop::Usage(reason)) => {
            eprintln!("heph: watch: {reason}");
            ExitCode::from(2)
        }
        Err(Stop::Could(reason)) => {
            eprintln!("heph: watch: {reason}");
            ExitCode::from(3)
        }
    }
}

fn watch(request: &Request, out: &mut impl Write) -> Result<(), Stop> {
    let repository = match request.target {
        Target::Ticket(_) => Some(
            github::repository_of(Path::new("."), request.repo.as_deref())
                .map_err(|error| Stop::Usage(error.to_string()))?,
        ),
        Target::Run(_) => None,
    };
    let token = worker::token().map_err(Stop::Usage)?;
    let client = Client::new(&request.control_plane, token).map_err(Stop::Usage)?;
    let id = match (&request.target, &repository) {
        (Target::Run(id), _) => id.clone(),
        (Target::Ticket(number), Some(repository)) => newest_run(&client, repository, *number)?,
        (Target::Ticket(_), None) => return Err(Stop::Usage("no repository".to_owned())),
    };
    follow(&client, &id, request, out)
}

/// What one read of the control plane came to.
enum Read {
    Said(Value),
    Missing,
}

/// Read a path that answers JSON, waiting out trouble that passes.
fn read(client: &Client, path: &str, interval: Duration) -> Result<Read, Stop> {
    let mut trouble = 0_u32;
    loop {
        match client.get(path) {
            Ok((200, text)) => {
                return serde_json::from_str(&text)
                    .map(Read::Said)
                    .map_err(|_| Stop::Could("the control plane's answer is not JSON".to_owned()));
            }
            Ok((404, _)) => return Ok(Read::Missing),
            Ok((401 | 403, _)) | Err(Failure::Denied) => {
                return Err(Stop::No(
                    "the control plane does not accept the token (it may be revoked, or its login no longer allowed to read)"
                        .to_owned(),
                ));
            }
            Ok((status, _)) => {
                return Err(Stop::Could(format!(
                    "the control plane answered {status} to a read it should answer"
                )));
            }
            Err(Failure::Trouble(why) | Failure::Refused(why)) => {
                trouble += 1;
                if trouble > MOST_TROUBLE {
                    return Err(Stop::Could(format!(
                        "the control plane could not be read after {MOST_TROUBLE} tries: {why}"
                    )));
                }
                let wait = interval
                    .saturating_mul(1 << trouble.min(10))
                    .min(LONGEST_WAIT);
                std::thread::sleep(wait);
            }
            Err(Failure::Lost) => {
                return Err(Stop::Could(
                    "the control plane said a lease was lost, which a read never has".to_owned(),
                ));
            }
        }
    }
}

/// The ticket's newest run, which is the one made last.
fn newest_run(
    client: &Client,
    repository: &contracts::repository::Repository,
    number: u64,
) -> Result<String, Stop> {
    let path = format!(
        "/api/tickets/{}/{}/{number}",
        repository.owner(),
        repository.name()
    );
    let none = || Stop::No(format!("no run for ticket #{number} in {repository}"));
    let Read::Said(ticket) = read(client, &path, INTERVAL)? else {
        return Err(none());
    };
    let runs = ticket["workloads"].as_array().ok_or_else(none)?;
    // Made last, by the time it was made; of those made together, the later in the list, which
    // the control plane keeps in the order they were made.
    runs.iter()
        .filter_map(|run| {
            Some((
                run["created_at"].as_str().unwrap_or_default(),
                run["id"].as_str()?,
            ))
        })
        .reduce(|newest, run| if run.0 >= newest.0 { run } else { newest })
        .map(|(_, id)| id.to_owned())
        .filter(|id| is_run_id(id))
        .ok_or_else(none)
}

fn follow(client: &Client, id: &str, request: &Request, out: &mut impl Write) -> Result<(), Stop> {
    let missing = || {
        Stop::No(format!(
            "no run {id}: the control plane has none by that id"
        ))
    };
    let mut cursor = 0_u64;
    loop {
        let (printed, ended, full) = page(client, id, cursor, request, out)?;
        if let Some(last) = printed {
            cursor = last;
        }
        if ended {
            return Ok(());
        }
        if printed.is_some() {
            if !full {
                std::thread::sleep(request.interval);
            }
            continue;
        }
        // Nothing new. The run has ended if its state says so and nothing was said between the
        // state being read and the events being read again.
        let Read::Said(state) = read(client, &format!("/api/workloads/{id}"), request.interval)?
        else {
            return Err(missing());
        };
        let going = state["state"]
            .as_str()
            .is_none_or(|state| GOING.contains(&state));
        if !going {
            let (printed, _, _) = page(client, id, cursor, request, out)?;
            if printed.is_none() {
                return Ok(());
            }
            cursor = printed.unwrap_or(cursor);
            continue;
        }
        std::thread::sleep(request.interval);
    }
}

/// Read the events after `cursor` and print what is new. Returns the last sequence number
/// printed (none if nothing was), whether the run's finishing event was among them, and whether
/// the page was a full one, so that there may be more at once.
fn page(
    client: &Client,
    id: &str,
    cursor: u64,
    request: &Request,
    out: &mut impl Write,
) -> Result<(Option<u64>, bool, bool), Stop> {
    let path = format!("/api/workloads/{id}/events?after={cursor}&limit={PAGE}");
    let Read::Said(answer) = read(client, &path, request.interval)? else {
        return Err(Stop::No(format!(
            "no run {id}: the control plane has none by that id"
        )));
    };
    let events = answer["events"]
        .as_array()
        .ok_or_else(|| Stop::Could("the control plane's answer has no events".to_owned()))?;
    let (mut last, mut ended) = (None, false);
    let mut at = cursor;
    for event in events {
        let Some(sequence) = event["sequence"].as_u64().filter(|sequence| *sequence > at) else {
            continue;
        };
        at = sequence;
        let kind = event["kind"].as_str().unwrap_or_default();
        let shown = if request.json {
            Some(json_line(event, kind))
        } else {
            line(event, kind)
        };
        if let Some(shown) = shown {
            writeln!(out, "{shown}")
                .and_then(|()| out.flush())
                .map_err(|_| Stop::Closed)?;
        }
        last = Some(sequence);
        if kind == "finished" {
            ended = true;
            break;
        }
    }
    Ok((last, ended, events.len() >= PAGE))
}

/// What one event is, as the body under its kind.
fn body<'a>(event: &'a Value, kind: &str) -> &'a Map<String, Value> {
    static NONE: std::sync::LazyLock<Map<String, Value>> = std::sync::LazyLock::new(Map::new);
    event["event"][kind].as_object().unwrap_or(&NONE)
}

/// One line for an event, or none for one that is not worth a line (a heartbeat, a cost), as the
/// page has it.
fn line(event: &Value, kind: &str) -> Option<String> {
    let text = describe(kind, body(event, kind))?;
    let time = event["time"].as_str().unwrap_or_default();
    let time = time
        .get(..19)
        .map_or_else(|| time.to_owned(), |t| format!("{t}Z"));
    Some(format!("{time}  {}", one_line(&text)))
}

fn text<'a>(body: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    body.get(key).and_then(Value::as_str)
}

/// A whole number the control plane may write as text, as the contract's 64-bit ones are.
fn whole(body: &Map<String, Value>, key: &str) -> Option<String> {
    match body.get(key)? {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

/// An enum as the contract writes it, `KIND_REVIEW`, in the words a person uses.
fn plain(value: Option<&str>, prefix: &str) -> String {
    let value = value.unwrap_or_default();
    value
        .strip_prefix(prefix)
        .and_then(|rest| rest.strip_prefix('_'))
        .unwrap_or(value)
        .to_ascii_lowercase()
}

/// A step's kind, round and lens in words: `review, round 1, rust`.
fn step_name(body: &Map<String, Value>) -> String {
    let mut parts = vec![plain(text(body, "kind"), "KIND")];
    if let Some(round) = whole(body, "round") {
        parts.push(format!("round {round}"));
    }
    if let Some(lens) = text(body, "lens").filter(|lens| !lens.is_empty()) {
        parts.push(lens.to_owned());
    }
    parts.retain(|part| !part.is_empty());
    parts.join(", ")
}

/// What an event says, as the run's page words it. This is the page's own rule, and the only
/// place that decides what of an event a person reads.
fn describe(kind: &str, body: &Map<String, Value>) -> Option<String> {
    let name = text(body, "name").unwrap_or_default();
    Some(match kind {
        "started" => format!(
            "Executor {} started",
            text(body, "executorVersion").unwrap_or_default()
        )
        .replace("  ", " "),
        "workspaceReady" => "Workspace ready".to_owned(),
        "gateStarted" => format!("Gate {name} started").replace("  ", " "),
        "gateFinished" => {
            let outcome = body
                .get("result")
                .and_then(|result| result.get("outcome"))
                .and_then(Value::as_str)
                .unwrap_or("finished");
            format!("Gate {name}: {outcome}").replace("  ", " ")
        }
        "stepStarted" => format!("Step started: {}", step_name(body)),
        "stepFinished" => {
            let verdict = text(body, "verdict").filter(|verdict| !verdict.is_empty());
            match verdict {
                Some(verdict) => format!("Step finished: {}: {verdict}", step_name(body)),
                None => format!("Step finished: {}", step_name(body)),
            }
        }
        "agentMessage" => text(body, "text")?.to_owned(),
        "toolCall" => format!("Called {}", if name.is_empty() { "a tool" } else { name }),
        "toolResult" => {
            if body.get("isError").and_then(Value::as_bool) == Some(true) {
                "A tool returned an error".to_owned()
            } else {
                "A tool returned".to_owned()
            }
        }
        "modelAnswered" => format!(
            "Answered by {}",
            text(body, "model").unwrap_or("a model it did not name")
        ),
        "skillLoaded" => format!("Loaded skill {name}").trim().to_owned(),
        "pullRequestOpened" => format!(
            "Opened pull request #{}",
            whole(body, "number").unwrap_or_default()
        )
        .trim()
        .to_owned(),
        "deliveryBegan" => "Began delivering".to_owned(),
        "finished" => format!("Finished: {}", plain(text(body, "outcome"), "OUTCOME")),
        "heartbeat" | "cost" => return None,
        other => other.to_owned(),
    })
}

/// An event as JSON, with in its body only the fields the run's page reads.
fn json_line(event: &Value, kind: &str) -> String {
    let from = body(event, kind);
    let mut kept = Map::new();
    let mut keep = |key: &str| {
        if let Some(value) = from.get(key) {
            kept.insert(key.to_owned(), value.clone());
        }
    };
    match kind {
        "started" => keep("executorVersion"),
        "agentMessage" => keep("text"),
        "toolCall" | "gateStarted" | "skillLoaded" => keep("name"),
        "toolResult" => keep("isError"),
        "modelAnswered" => keep("model"),
        "pullRequestOpened" => keep("number"),
        "finished" => keep("outcome"),
        "stepStarted" | "stepFinished" => {
            for key in ["kind", "round", "lens", "verdict"] {
                keep(key);
            }
        }
        "gateFinished" => {
            keep("name");
            if let Some(outcome) = from.get("result").and_then(|result| result.get("outcome")) {
                kept.insert(
                    "result".to_owned(),
                    serde_json::json!({ "outcome": outcome }),
                );
            }
        }
        _ => {}
    }
    if let Some(Value::String(said)) = kept.get_mut("text") {
        *said = clean(said);
    }
    serde_json::json!({
        "sequence": event["sequence"],
        "time": event["time"],
        "kind": kind,
        "event": { kind: kept },
    })
    .to_string()
}

/// Text without terminal escapes and control characters, which the page does not show either: an
/// agent wrote it after reading things it did not control.
fn clean(text: &str) -> String {
    let mut cleaned = String::with_capacity(text.len());
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '\u{1b}' => {
                if characters.peek() == Some(&'[') {
                    characters.next();
                    for next in characters.by_ref() {
                        if next.is_ascii_alphabetic() {
                            break;
                        }
                    }
                }
            }
            '\n' | '\t' | '\r' => cleaned.push(character),
            other if other.is_control() => {}
            other => cleaned.push(other),
        }
    }
    cleaned
}

/// Text cleaned and put on one line.
fn one_line(text: &str) -> String {
    clean(text).split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ticket_number_and_a_run_id_are_told_apart() {
        assert_eq!(target("12"), Ok(Target::Ticket(12)));
        assert_eq!(target("#12"), Ok(Target::Ticket(12)));
        assert_eq!(
            target("0D7A1C3E-6F2B-4B8A-9A31-2F6C9E1D4B55"),
            Ok(Target::Run(
                "0d7a1c3e-6f2b-4b8a-9a31-2f6c9e1d4b55".to_owned()
            ))
        );
        assert!(target("0").is_err());
        assert!(target("../etc").is_err());
        assert!(target("0d7a1c3e-6f2b-4b8a-9a31-2f6c9e1d4b5").is_err());
    }

    #[test]
    fn escapes_and_control_characters_are_taken_out() {
        assert_eq!(clean("a\u{1b}[31mb\u{1b}[0m\u{7}c"), "abc");
        assert_eq!(one_line("a\n\n b\t c"), "a b c");
    }
}
