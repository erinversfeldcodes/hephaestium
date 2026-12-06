//! The check that makes an entry usable: the tests its change added fail at the base and pass at
//! the reference. It is run in scratch clones, and an entry is marked verified only when it was.

use std::os::unix::process::CommandExt as _;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use toml_edit::{DocumentMut, value};

use super::corpus::{self, Entry};

/// What became of one entry.
pub enum Result {
    Verified(String),
    NotVerified(String),
    NotRun(String),
}

struct Ran {
    passed: bool,
    output: String,
}

fn git(directory: &Path, args: &[&str]) -> std::result::Result<(), String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(directory)
        .args(args)
        .output()
        .map_err(|e| format!("git could not be run: {e}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "git {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

fn run(entry: &Entry, checkout: &Path, limit: Duration) -> std::result::Result<Ran, String> {
    let directory = entry
        .test_workdir
        .as_ref()
        .map_or_else(|| checkout.to_path_buf(), |dir| checkout.join(dir));
    let log = checkout.join(".heph-eval-test.log");
    let file = std::fs::File::create(&log).map_err(|e| e.to_string())?;
    let mut child = Command::new(&entry.test_command[0])
        .args(&entry.test_command[1..])
        .current_dir(&directory)
        .stdin(Stdio::null())
        .stdout(Stdio::from(file.try_clone().map_err(|e| e.to_string())?))
        .stderr(Stdio::from(file))
        // Its own group, so that a timeout can stop what it started as well.
        .process_group(0)
        .spawn()
        .map_err(|e| format!("could not start {}: {e}", entry.test_command[0]))?;
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            break Some(status);
        }
        if started.elapsed() > limit {
            crate::process::stop_everything_started_by(&child);
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let text = std::fs::read_to_string(&log).unwrap_or_default();
    let tail: Vec<&str> = text.lines().rev().take(12).collect();
    let output = tail.into_iter().rev().collect::<Vec<_>>().join("\n");
    match status {
        Some(status) => Ok(Ran {
            passed: status.success(),
            output,
        }),
        None => Err(format!(
            "{} took longer than {} seconds",
            entry.id,
            limit.as_secs()
        )),
    }
}

/// Whether a failing run failed on a test: something said a test ran and did not hold. A
/// command that could not start, a package that is not there or a build that did not finish is
/// not that, and it says nothing about whether the tests catch what the change fixed.
fn failed_a_test(output: &str) -> bool {
    [
        "panicked at",
        "assertion",
        "test result: FAILED",
        "AssertionError",
        " FAIL ",
        "Failure:",
        "failures:",
    ]
    .iter()
    .any(|sign| output.contains(sign))
}

/// Run one entry's tests at its base, with the tests of its change put there, and at its
/// reference.
///
/// # Errors
///
/// Returns why a checkout or a run could not be made.
pub fn one(
    entry: &Entry,
    repo: &Path,
    scratch: &Path,
    limit: Duration,
) -> std::result::Result<Result, String> {
    if !entry.needs.is_empty() {
        return Ok(Result::NotRun(format!(
            "needs {}",
            entry.needs.join(" and ")
        )));
    }
    if entry.test_command.is_empty() {
        return Ok(Result::NotRun(
            "no test_command is named for its tests".to_owned(),
        ));
    }
    let (Some(base), Some(reference)) = (&entry.base_commit, &entry.reference_commit) else {
        return Ok(Result::NotRun(
            "it names no base or reference commit".to_owned(),
        ));
    };
    let at = scratch.join(&entry.id);
    let _ = std::fs::remove_dir_all(&at);
    std::fs::create_dir_all(scratch).map_err(|e| e.to_string())?;
    let output = Command::new("git")
        .args(["clone", "-q", "--shared", "--no-checkout"])
        .arg(repo)
        .arg(&at)
        .output()
        .map_err(|e| format!("git could not be run: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "git clone: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    git(&at, &["checkout", "-q", "--detach", base])?;
    let mut put = vec!["checkout", "-q", reference, "--"];
    put.extend(entry.tests.iter().map(String::as_str));
    git(&at, &put)?;
    let before = run(entry, &at, limit)?;
    if before.passed {
        return Ok(Result::NotVerified("the tests pass at the base".to_owned()));
    }
    if !failed_a_test(&before.output) {
        return Ok(Result::NotVerified(format!(
            "the tests fail at the base only as a build or setup error, not on a test: {}",
            before.output.lines().last().unwrap_or_default()
        )));
    }
    git(&at, &["checkout", "-q", "-f", "--detach", reference])?;
    let after = run(entry, &at, limit)?;
    if !after.passed {
        return Ok(Result::NotVerified(format!(
            "the tests fail at the reference: {}",
            after.output.lines().last().unwrap_or_default()
        )));
    }
    Ok(Result::Verified(
        "the tests fail at the base on a test and pass at the reference".to_owned(),
    ))
}

/// Record what was seen in `corpus.toml`, leaving the rest of the file as it was.
///
/// # Errors
///
/// Returns why the file could not be changed.
pub fn record(
    directory: &Path,
    id: &str,
    verified: bool,
    note: &str,
) -> std::result::Result<(), String> {
    let path = directory.join(corpus::CORPUS_FILE);
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut document: DocumentMut = text
        .parse()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let entries = document["entry"]
        .as_array_of_tables_mut()
        .ok_or("the corpus has no entries")?;
    let table = entries
        .iter_mut()
        .find(|t| t.get("id").and_then(|v| v.as_str()) == Some(id))
        .ok_or_else(|| format!("no entry {id}"))?;
    table["verified"] = value(verified);
    table["verified_note"] = value(note);
    std::fs::write(&path, document.to_string()).map_err(|e| format!("{}: {e}", path.display()))
}
