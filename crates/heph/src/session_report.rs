//! Telling the control plane about a person's sittings in a run, after the run ended.
//!
//! `heph attach` writes a started line and an ended line to `interactive-sessions.jsonl` in the
//! run's directory. This reads that file, makes from each sitting that ended the contract's
//! `InteractiveSession` (its JSON mapping) and sends the ones the control plane has not yet
//! kept. The file is the queue: what the control plane acknowledged is written to a file beside
//! it, so nothing is sent again by this machine, and the control plane keeps a sitting once
//! however often it is sent (by when it started and the process), so a request that was cut
//! and made again, or made from two places, records it once.
//!
//! Only the fields of the message are read from a line. What a line holds besides them is
//! never sent, and a value that could be a credential, or is not shaped as the field is, is
//! left out: the message has no room for what was typed or answered, and this makes sure the
//! file cannot put some in.

use std::collections::BTreeSet;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Map, Value, json};

use crate::attach::SESSIONS_FILE;
use crate::layout;
use crate::link::{Client, Failure};

/// What is kept beside the sittings file: the key of each sitting the control plane has kept.
pub const REPORTED_FILE: &str = "interactive-sessions.reported";

/// The most characters of an operating system user name that is sent.
const LONGEST_USER: usize = 32;

/// The most characters of a GitHub login, which is what the code host allows.
const LONGEST_LOGIN: usize = 39;

/// How often one try to report is made when the control plane gives trouble, and the wait before
/// the second. The worker's sweep tries again later, so this is not made to last.
const TRIES: u32 = 3;
const FIRST_WAIT: Duration = Duration::from_millis(500);

/// What the start of a credential looks like. A value that starts so is not a name.
const TOKEN_STARTS: [&str; 7] = ["hdt_", "ghp_", "ghs_", "gho_", "ghu_", "github_pat_", "sk-"];

/// A sitting that ended, as the contract's message, and the key it is kept under.
#[derive(Debug, PartialEq)]
pub struct Sitting {
    pub key: String,
    pub message: Value,
}

/// The sittings in a run's file that ended, in the order they started.
#[must_use]
pub fn sittings(directory: &Path, client: Option<&Client>) -> Vec<Sitting> {
    let Ok(text) = std::fs::read_to_string(directory.join(SESSIONS_FILE)) else {
        return Vec::new();
    };
    let lines: Vec<Value> = text
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    let mut found = Vec::new();
    for ended in lines.iter().filter(|line| line["event"] == "ended") {
        // An ended line says when it started, or the started line of the same container does,
        // as one written before that was kept does.
        let started = ended["startedAt"].as_str().or_else(|| {
            lines
                .iter()
                .find(|line| line["event"] == "started" && line["container"] == ended["container"])
                .and_then(|line| line["at"].as_str())
        });
        let (Some(started), Some(finished)) = (started.filter(|t| a_time(t)), ended["at"].as_str())
        else {
            continue;
        };
        if !a_time(finished) {
            continue;
        }
        let process = ended["process"]
            .as_u64()
            .and_then(|process| u32::try_from(process).ok())
            .unwrap_or(0);
        let mut message = Map::new();
        let mut name =
            |field: &str, value: Option<&str>, longest: usize, allowed: fn(char) -> bool| {
                if let Some(value) = value.filter(|value| {
                    !value.is_empty()
                        && value.chars().count() <= longest
                        && value.chars().all(allowed)
                        && !TOKEN_STARTS.iter().any(|start| value.starts_with(start))
                        && !client.is_some_and(|client| client.holds_token_in(value))
                }) {
                    message.insert(field.to_owned(), json!(value));
                }
            };
        name("osUser", ended["user"].as_str(), LONGEST_USER, |c| {
            c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')
        });
        name(
            "githubLogin",
            ended["githubLogin"].as_str(),
            LONGEST_LOGIN,
            |c| c.is_ascii_alphanumeric() || c == '-',
        );
        message.insert("startedAt".to_owned(), json!(started));
        message.insert("endedAt".to_owned(), json!(finished));
        message.insert(
            "seconds".to_owned(),
            json!(ended["seconds"].as_u64().unwrap_or(0).to_string()),
        );
        if let Some(code) = ended["exitCode"]
            .as_i64()
            .and_then(|code| i32::try_from(code).ok())
        {
            message.insert("exitCode".to_owned(), json!(code));
        }
        // Whatever the line says, a person's sitting holds a person's turns.
        message.insert("turnsBy".to_owned(), json!("person"));
        message.insert("process".to_owned(), json!(process));
        found.push(Sitting {
            key: format!("{started}/{process}"),
            message: Value::Object(message),
        });
    }
    found
}

/// A time as the contract writes one: to the second, in UTC.
fn a_time(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 20
        && bytes[19] == b'Z'
        && bytes[10] == b'T'
        && text
            .char_indices()
            .all(|(at, c)| matches!(at, 4 | 7 | 10 | 13 | 16 | 19) || c.is_ascii_digit())
}

fn reported_keys(directory: &Path) -> BTreeSet<String> {
    std::fs::read_to_string(directory.join(REPORTED_FILE))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// Report what of a run's sittings the control plane has not been told, and note what it
/// kept. Returns how many were kept.
///
/// # Errors
///
/// Returns the failure of the request, with nothing noted, so the next try sends them again.
pub fn report_run(client: &Client, id: &str, directory: &Path) -> Result<usize, Failure> {
    let kept = reported_keys(directory);
    let pending: Vec<Sitting> = sittings(directory, Some(client))
        .into_iter()
        .filter(|sitting| !kept.contains(&sitting.key))
        .collect();
    if pending.is_empty() {
        return Ok(0);
    }
    let messages: Vec<Value> = pending.iter().map(|s| s.message.clone()).collect();
    client.interactive_sessions(id, &messages)?;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(directory.join(REPORTED_FILE))
        .map_err(|error| Failure::Trouble(format!("could not note what was kept: {error}")))?;
    for sitting in &pending {
        writeln!(file, "{}", sitting.key)
            .map_err(|error| Failure::Trouble(format!("could not note what was kept: {error}")))?;
    }
    Ok(pending.len())
}

/// Report one run's sittings, trying again a few times while the control plane has trouble.
///
/// # Errors
///
/// Returns the failure that ended the tries.
pub fn report_run_with_tries(
    client: &Client,
    id: &str,
    directory: &Path,
) -> Result<usize, Failure> {
    let mut wait = FIRST_WAIT;
    for attempt in 1..=TRIES {
        match report_run(client, id, directory) {
            Err(Failure::Trouble(_)) if attempt < TRIES => {
                std::thread::sleep(wait);
                wait *= 2;
            }
            other => return other,
        }
    }
    Ok(0)
}

/// Report every run's sittings that the control plane has not been told of, as the worker's
/// sweep does. A failure is said and left for the next sweep. Returns how many were kept.
#[must_use]
pub fn report_pending(client: &Client, runs: &Path) -> usize {
    let mut sent = 0;
    for (id, directory) in runs_with_sittings(runs) {
        match report_run(client, &id, &directory) {
            Ok(count) => sent += count,
            Err(failure) => eprintln!(
                "heph: could not report the sittings in run {id} ({failure}); they are tried again"
            ),
        }
    }
    sent
}

/// The runs under `runs` that have a file of sittings, each with its workload's id. A link is
/// never entered.
fn runs_with_sittings(runs: &Path) -> Vec<(String, PathBuf)> {
    let directories = |parent: &Path| -> Vec<PathBuf> {
        std::fs::read_dir(parent)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .map(|entry| entry.path())
            .collect()
    };
    directories(runs)
        .iter()
        .flat_map(|repository| directories(repository))
        .filter(|run| run.join(SESSIONS_FILE).is_file())
        .filter_map(|run| {
            let id = layout::parts(run.file_name()?.to_str()?)?.1.to_owned();
            Some((id, run))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn directory(lines: &[Value]) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "heph-session-report-{}-{}",
            std::process::id(),
            lines.len()
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("a directory");
        let text: Vec<String> = lines.iter().map(Value::to_string).collect();
        std::fs::write(path.join(SESSIONS_FILE), text.join("\n")).expect("a file");
        path
    }

    #[test]
    fn a_started_line_with_no_ended_line_is_not_a_sitting_that_can_be_reported() {
        let path = directory(&[
            json!({"event": "started", "at": "2026-12-01T10:00:00Z", "container": "c"}),
        ]);
        assert_eq!(sittings(&path, None).len(), 0);
        let _ = std::fs::remove_dir_all(path);
    }

    #[test]
    fn a_line_from_before_the_ended_line_said_when_it_started_is_paired_by_its_container() {
        let path = directory(&[
            json!({"event": "started", "at": "2026-12-01T10:00:00Z", "container": "c", "user": "erin"}),
            json!({"event": "ended", "at": "2026-12-01T10:05:00Z", "container": "c", "user": "erin", "seconds": 300, "exitCode": 0}),
        ]);
        let found = sittings(&path, None);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].message["startedAt"], "2026-12-01T10:00:00Z");
        assert_eq!(found[0].key, "2026-12-01T10:00:00Z/0");
        let _ = std::fs::remove_dir_all(path);
    }

    #[test]
    fn what_could_be_a_credential_or_is_not_a_name_is_left_out() {
        let path = directory(&[
            json!({"event": "started", "at": "2026-12-01T10:00:00Z", "container": "c"}),
            json!({"event": "ended", "at": "2026-12-01T10:05:00Z", "container": "c",
                "user": "ghs_abcdefghijklmnopqrstuvwxyz", "githubLogin": "has spaces", "seconds": 300}),
        ]);
        let message = &sittings(&path, None)[0].message;
        assert!(message.get("osUser").is_none(), "{message}");
        assert!(message.get("githubLogin").is_none(), "{message}");
        let _ = std::fs::remove_dir_all(path);
    }

    #[test]
    fn a_time_is_to_the_second_in_utc() {
        assert!(a_time("2026-12-01T10:00:00Z"));
        assert!(!a_time("yesterday"));
        assert!(!a_time("2026-12-01 10:00:00Z"));
        assert!(!a_time("2026-12-01T10:00:00+02:00"));
    }
}
