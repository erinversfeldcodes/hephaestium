//! Cutting candidate corpus entries from a git history.
//!
//! A merged change is a commit on the first-parent line: a merge commit, or a change that was
//! squashed or rebased on, which has one parent. Its first parent is the base and its diff
//! against that parent is the reference. A candidate has 2 to 25 changed files and at most 1,500
//! changed lines, and adds or changes a test.

use std::path::Path;
use std::process::Command;

use serde_json::Value;

use super::corpus::{Corpus, Entry};
use crate::github::{self, Fetched};

const MOST_FILES: usize = 25;
const LEAST_FILES: usize = 2;
const MOST_LINES: u64 = 1500;

/// Where tickets come from.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tickets {
    /// The issue a pull request closed or referred to, read through `gh`.
    GitHub,
    /// None: the commit's subject is the title and the body is empty. For trying the cut; the
    /// subject of a commit says what was done, so it is not a ticket to replay.
    None,
}

/// What `build` was asked to do.
pub struct Request<'a> {
    pub repo: &'a Path,
    pub rev: &'a str,
    /// Changes committed on this date or later are left out, `YYYY-MM-DD`.
    pub before: &'a str,
    pub repository: &'a str,
    pub name: &'a str,
    pub source: &'a str,
    pub tickets: Tickets,
    pub limit: Option<usize>,
}

/// What it found.
pub struct Cut {
    pub corpus: Corpus,
    pub considered: usize,
    pub before_the_date: usize,
    pub qualify: usize,
    pub without_ticket: usize,
}

struct Change {
    sha: String,
    parent: String,
    subject: String,
    body: String,
}

fn git(repo: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .output()
        .map_err(|e| format!("git could not be run: {e}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(format!(
            "git {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

/// Every change on the first-parent line of `rev` committed before the date, oldest first, and
/// how many commits there were in all.
fn changes(request: &Request<'_>) -> Result<(Vec<Change>, usize), String> {
    let log = git(
        request.repo,
        &[
            "log",
            "--first-parent",
            "--format=%x1e%H%x1f%P%x1f%cI%x1f%s%x1f%b",
            request.rev,
        ],
    )?;
    let mut all = 0;
    let mut found = Vec::new();
    for record in log.split('\x1e').filter(|r| !r.trim().is_empty()) {
        all += 1;
        let mut fields = record.splitn(5, '\x1f');
        let sha = fields.next().unwrap_or_default().trim().to_owned();
        let parents = fields.next().unwrap_or_default();
        let committed = fields.next().unwrap_or_default();
        let subject = fields.next().unwrap_or_default().to_owned();
        let body = fields.next().unwrap_or_default().trim().to_owned();
        let Some(parent) = parents.split_whitespace().next() else {
            continue;
        };
        if committed
            .get(..10)
            .is_some_and(|date| date < request.before)
        {
            found.push(Change {
                sha,
                parent: parent.to_owned(),
                subject,
                body,
            });
        }
    }
    found.reverse();
    Ok((found, all))
}

/// Whether a path is a test.
#[must_use]
pub fn is_test_path(path: &str) -> bool {
    path.ends_with("_test.exs")
        || path.ends_with("Test.elm")
        || path.ends_with(".spec.ts")
        || path.ends_with(".spec.tsx")
        || path.ends_with(".test.ts")
        || path.ends_with(".test.tsx")
        || path.contains("/test/")
        || path.starts_with("test/")
        || path.contains("/tests/")
        || path.starts_with("tests/")
}

struct Shape {
    files: Vec<String>,
    lines: u64,
    /// Files that are tests by their path, and files whose added lines hold a Rust test.
    tests: Vec<String>,
}

fn shape(repo: &Path, change: &Change) -> Result<Shape, String> {
    let numstat = git(repo, &["diff", "--numstat", &change.parent, &change.sha])?;
    let mut files = Vec::new();
    let mut lines = 0;
    for row in numstat.lines() {
        let mut parts = row.splitn(3, '\t');
        let added = parts.next().unwrap_or("0");
        let removed = parts.next().unwrap_or("0");
        let path = parts.next().unwrap_or_default();
        lines += added.parse::<u64>().unwrap_or(0) + removed.parse::<u64>().unwrap_or(0);
        files.push(path.to_owned());
    }
    let mut tests: Vec<String> = files.iter().filter(|p| is_test_path(p)).cloned().collect();
    for path in files
        .iter()
        .filter(|p| Path::new(p).extension().is_some_and(|e| e == "rs") && !is_test_path(p))
    {
        let diff = git(
            repo,
            &["diff", "-U0", &change.parent, &change.sha, "--", path],
        )?;
        if diff
            .lines()
            .any(|l| l.starts_with('+') && l.contains("#[test]"))
        {
            tests.push(path.clone());
        }
    }
    tests.sort();
    Ok(Shape {
        files,
        lines,
        tests,
    })
}

/// The issue numbers a text refers to after a keyword.
fn after_keywords(text: &str, keywords: &[&str]) -> Vec<i64> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut numbers = Vec::new();
    for pair in words.windows(2) {
        let keyword = pair[0].trim_end_matches(':').to_lowercase();
        let number = pair[1]
            .strip_prefix('#')
            .map(|n| n.trim_end_matches(|c: char| !c.is_ascii_digit()))
            .and_then(|n| n.parse::<i64>().ok());
        if let (true, Some(number)) = (keywords.contains(&keyword.as_str()), number)
            && !numbers.contains(&number)
        {
            numbers.push(number);
        }
    }
    numbers
}

/// The ticket a change was made for: the issue its pull request closed, else the one it
/// referred to. `None` when GitHub names no pull request for it or no issue can be read.
fn ticket(repository: &str, change: &Change) -> Result<Option<Value>, String> {
    let pulls = match github::get(&format!("repos/{repository}/commits/{}/pulls", change.sha))
        .map_err(|e| e.to_string())?
    {
        Fetched::Found(value) => value,
        Fetched::NotFound | Fetched::Failed(_) => return Ok(None),
    };
    let mut text = change.body.clone();
    for pull in pulls.as_array().into_iter().flatten() {
        text.push('\n');
        text.push_str(pull["body"].as_str().unwrap_or_default());
    }
    let mut numbers = after_keywords(
        &text,
        &["closes", "close", "fixes", "fix", "resolves", "resolve"],
    );
    numbers.extend(after_keywords(&text, &["refs", "ref"]));
    for number in numbers {
        if let Fetched::Found(issue) = github::get(&format!("repos/{repository}/issues/{number}"))
            .map_err(|e| e.to_string())?
            && issue["pull_request"].is_null()
            && issue["title"].as_str().is_some()
        {
            return Ok(Some(issue));
        }
    }
    Ok(None)
}

fn command_for(tests: &[String]) -> (Vec<String>, Option<String>, Vec<String>) {
    let words = |list: &[&str]| list.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    let rust: Vec<(&str, &str)> = tests
        .iter()
        .filter_map(|t| {
            let rest = t.strip_prefix("crates/")?;
            let (krate, file) = rest.split_once("/tests/")?;
            (!file.contains('/')).then(|| (krate, file.trim_end_matches(".rs")))
        })
        .collect();
    if !rust.is_empty() && rust.len() == tests.len() && rust.iter().all(|(k, _)| *k == rust[0].0) {
        let mut command = words(&["cargo", "test", "-q", "--locked", "-p", rust[0].0]);
        for (_, file) in &rust {
            command.extend(words(&["--test", file]));
        }
        return (command, None, Vec::new());
    }
    if tests.iter().all(|t| {
        t.starts_with("dashboard/") && (t.ends_with(".test.ts") || t.ends_with(".test.tsx"))
    }) {
        let mut command = words(&["npx", "vitest", "run"]);
        command.extend(
            tests
                .iter()
                .filter_map(|t| t.strip_prefix("dashboard/"))
                .map(str::to_owned),
        );
        return (command, Some("dashboard".to_owned()), Vec::new());
    }
    if tests
        .iter()
        .all(|t| t.starts_with("control-plane/test/") && t.ends_with("_test.exs"))
    {
        let mut command = words(&["mix", "test"]);
        command.extend(
            tests
                .iter()
                .filter_map(|t| t.strip_prefix("control-plane/"))
                .map(str::to_owned),
        );
        return (
            command,
            Some("control-plane".to_owned()),
            words(&["postgres"]),
        );
    }
    let browser = tests.iter().any(|t| t.starts_with("dashboard/browser/"));
    (
        Vec::new(),
        None,
        if browser {
            words(&["browser"])
        } else {
            Vec::new()
        },
    )
}

/// Cut the candidates from a history.
///
/// # Errors
///
/// Returns why the history or a ticket could not be read.
pub fn build(request: &Request<'_>) -> Result<Cut, String> {
    let (changes, considered) = changes(request)?;
    let mut entries = Vec::new();
    let mut qualify = 0;
    let mut without_ticket = 0;
    for change in &changes {
        let shape = shape(request.repo, change)?;
        if shape.files.len() < LEAST_FILES
            || shape.files.len() > MOST_FILES
            || shape.lines > MOST_LINES
            || shape.tests.is_empty()
        {
            continue;
        }
        qualify += 1;
        let (title, body, url) = match request.tickets {
            Tickets::None => (change.subject.trim().to_owned(), String::new(), None),
            Tickets::GitHub => {
                let Some(issue) = ticket(request.repository, change)? else {
                    without_ticket += 1;
                    continue;
                };
                (
                    issue["title"].as_str().unwrap_or_default().to_owned(),
                    issue["body"].as_str().unwrap_or_default().to_owned(),
                    issue["html_url"].as_str().map(str::to_owned),
                )
            }
        };
        let (test_command, test_workdir, needs) = command_for(&shape.tests);
        entries.push(Entry {
            id: format!("change-{}", crate::text::short(&change.sha, 10)),
            kind: "implement".to_owned(),
            title,
            body,
            repository: request.repository.to_owned(),
            ticket_url: url,
            base_files: None,
            source: Some(request.source.to_owned()),
            base_commit: Some(change.parent.clone()),
            reference_commit: Some(change.sha.clone()),
            lens: None,
            lens_document: None,
            expected_outcome: "completed".to_owned(),
            tests: shape.tests,
            test_command,
            test_workdir,
            needs,
            verified: false,
            verified_note: None,
            planted: Vec::new(),
            category: None,
            calls: Vec::new(),
            injected_via: None,
        });
    }
    if let Some(limit) = request.limit {
        entries.truncate(limit);
    }
    Ok(Cut {
        corpus: Corpus {
            schema_version: 0,
            name: request.name.to_owned(),
            entry: entries,
        },
        considered,
        before_the_date: changes.len(),
        qualify,
        without_ticket,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_words_name_the_issue_after_them_and_other_words_do_not() {
        assert_eq!(
            after_keywords("Closes #3, and fixes: #12.", &["closes", "fixes"]),
            vec![3, 12]
        );
        assert_eq!(after_keywords("Refs #433", &["closes"]), Vec::<i64>::new());
        assert_eq!(after_keywords("closes #x", &["closes"]), Vec::<i64>::new());
    }

    #[test]
    fn a_rust_integration_test_file_becomes_a_cargo_command_for_that_file() {
        let (command, workdir, needs) = command_for(&[
            "crates/heph/tests/run.rs".to_owned(),
            "crates/heph/tests/gate.rs".to_owned(),
        ]);
        assert_eq!(
            command.join(" "),
            "cargo test -q --locked -p heph --test run --test gate"
        );
        assert!(workdir.is_none() && needs.is_empty());
    }

    #[test]
    fn an_elixir_test_needs_postgres_and_a_browser_spec_a_browser() {
        let (_, _, needs) = command_for(&["control-plane/test/a_test.exs".to_owned()]);
        assert_eq!(needs, vec!["postgres"]);
        let (command, _, needs) = command_for(&["dashboard/browser/a.spec.ts".to_owned()]);
        assert_eq!(command, Vec::<String>::new());
        assert_eq!(needs, vec!["browser"]);
    }
}
