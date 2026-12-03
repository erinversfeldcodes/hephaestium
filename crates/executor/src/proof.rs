//! The red-first check: a change is proven by a test that fails without it and passes with it.
//!
//! The tests the agent added or changed are found among what it changed. Each is run with the
//! change taken out and the tests kept, which is the base the tests are to fail on, and run again
//! on the change. A test that passes on the base proves nothing, one that fails on the change
//! fails what it is for, and a change to code that has tests to run, with none added, is said to
//! be untested. Nothing here stops a delivery: it says what was found, in the record and in the
//! pull request's description, for the reviewers and the person who merges.
//!
//! The change is taken out of the workspace by swapping files, and put back from a copy of each
//! made first, whatever happens in between; the workspace is the agent's work and must come back
//! byte for byte.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use contracts::v1alpha1::{TestProof, test_proof::Verdict};
use heph::gate::{self, Outcome};
use heph::manifest::{Component, Manifest};
use heph::process::Tick;
use serde::{Deserialize, Serialize};

/// How long one test file may run, on the base and on the change.
const TEST_TIMEOUT_SECONDS: u64 = 600;

/// How many test files are run, and for how long in all. A change that adds more, or whose tests
/// take longer, has the rest left unproven and said so, since the check must not take the run's
/// time or hold the executor silent.
const MOST_FILES: usize = 20;
const MOST_SECONDS: u64 = 900;

/// What the check found: each test's proof, and whether code with tests to run was left
/// without one.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    pub proofs: Vec<Proof>,
    pub untested: bool,
}

/// One test, as it is written beside the record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proof {
    pub path: String,
    pub sha256: String,
    pub base: String,
    pub change: String,
    pub verdict: String,
}

/// Where the check leaves what it found, beside the workspace, for the description.
#[must_use]
pub fn found_path(workspace: &Path) -> PathBuf {
    let name = workspace
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    workspace.with_file_name(format!("{name}.proofs.json"))
}

/// What the check found, as it was left, or nothing.
#[must_use]
pub fn read(workspace: &Path) -> Found {
    fs::read_to_string(found_path(workspace))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// The record's form of what was found.
#[must_use]
pub fn for_the_record(found: &Found) -> Vec<TestProof> {
    found
        .proofs
        .iter()
        .map(|proof| TestProof {
            path: proof.path.clone(),
            sha256: proof.sha256.clone(),
            base: proof.base.clone(),
            change: proof.change.clone(),
            verdict: match proof.verdict.as_str() {
                "proven" => Verdict::Proven,
                "passes on the base" => Verdict::PassesOnBase,
                "fails on the change" => Verdict::FailsOnChange,
                _ => Verdict::CouldNotRun,
            } as i32,
        })
        .collect()
}

/// Whether a file is a test: it is in a directory of tests, or named as one.
#[must_use]
pub fn is_test_file(path: &str) -> bool {
    let mut parts: Vec<&str> = path.split('/').collect();
    let name = parts.pop().unwrap_or_default();
    parts
        .iter()
        .any(|part| matches!(*part, "tests" | "test" | "spec" | "__tests__"))
        || name.starts_with("test_")
        || ["_test.", ".test.", ".spec.", "_spec."]
            .iter()
            .any(|marker| name.contains(marker))
}

/// The component that owns a file, when it has a command for the tests of changed files.
fn tested_by<'a>(manifest: &'a Manifest, file: &str) -> Option<(&'a str, &'a Component)> {
    manifest.components.iter().find_map(|(name, component)| {
        let owns = gate::matches_any(&component.paths, std::slice::from_ref(&file.to_owned()))
            .unwrap_or(false);
        (owns && component.test_changed.is_some()).then_some((name.as_str(), component))
    })
}

/// Run the check over what the agent changed since `base`, in `workspace`. The workspace is as
/// it was when this returns.
pub fn check(
    manifest: &Manifest,
    workspace: &Path,
    base: &str,
    changed: &[String],
    environment: &[(String, String)],
    notify: &dyn Fn(&str),
    tick: &mut Tick<'_>,
) -> Found {
    let (tests, code): (Vec<&String>, Vec<&String>) =
        changed.iter().partition(|file| is_test_file(file));
    let tests: Vec<&String> = tests
        .into_iter()
        .filter(|file| tested_by(manifest, file).is_some() && workspace.join(file).is_file())
        .collect();
    let untested = tests.is_empty() && code.iter().any(|file| tested_by(manifest, file).is_some());
    if tests.is_empty() {
        return Found {
            proofs: Vec::new(),
            untested,
        };
    }

    // With the change out and the tests in, run each test, then put the change back. Past the
    // bound, a test is not run, and says so.
    let began = std::time::Instant::now();
    let within = |at: usize| at < MOST_FILES && began.elapsed().as_secs() < MOST_SECONDS;
    let swapped = Swap::out(workspace, base, &code);
    let on_base: Vec<String> = tests
        .iter()
        .enumerate()
        .map(|(at, file)| {
            if within(at) {
                run_one(manifest, workspace, file, environment, notify, tick)
            } else {
                "not run".to_owned()
            }
        })
        .collect();
    drop(swapped);

    let proofs = tests
        .iter()
        .enumerate()
        .zip(on_base)
        .map(|((at, file), base)| {
            let change = if base != "not run" && within(at) {
                run_one(manifest, workspace, file, environment, notify, tick)
            } else {
                "not run".to_owned()
            };
            let verdict = verdict(&base, &change);
            Proof {
                path: (*file).clone(),
                sha256: fs::read(workspace.join(file))
                    .map(|bytes| crate::stream::sha256_hex(&bytes))
                    .unwrap_or_default(),
                base,
                change,
                verdict: verdict.to_owned(),
            }
        })
        .collect();
    Found {
        proofs,
        untested: false,
    }
}

fn verdict(base: &str, change: &str) -> &'static str {
    match (base, change) {
        ("not run", _) | (_, "not run") => "could not run",
        (_, "failed" | "timed out") => "fails on the change",
        ("passed", _) => "passes on the base",
        _ => "proven",
    }
}

/// Run one test file through its component's command for the tests of changed files.
fn run_one(
    manifest: &Manifest,
    workspace: &Path,
    file: &str,
    environment: &[(String, String)],
    notify: &dyn Fn(&str),
    tick: &mut Tick<'_>,
) -> String {
    let Some((_, component)) = tested_by(manifest, file) else {
        return "not run".to_owned();
    };
    let Some(command) = &component.test_changed else {
        return "not run".to_owned();
    };
    let root = component.root.trim_end_matches('/');
    let relative = if root == "." || root.is_empty() {
        file.to_owned()
    } else {
        file.strip_prefix(&format!("{root}/"))
            .unwrap_or(file)
            .to_owned()
    };
    let mut words = command.clone();
    words.push(relative);
    let words = gate::wrap(manifest, &words, |name| std::env::var(name).ok());
    let declared = heph::manifest::Gate {
        run: words.clone(),
        when_paths: None,
        timeout_seconds: TEST_TIMEOUT_SECONDS,
        result: None,
        requires: std::collections::BTreeMap::new(),
        ci_check: None,
    };
    // The executor says it is alive while a test runs, which can be long; a silent one is
    // stopped by whoever is waiting for it, in the middle of the swap.
    match gate::run_with_tail(
        "red-first",
        &declared,
        words,
        &workspace.join(root),
        environment,
        notify,
        None,
        Some(tick.reborrow()),
    ) {
        Ok(result) => match result.outcome {
            Outcome::Passed => "passed",
            Outcome::TimedOut => "timed out",
            _ => "failed",
        }
        .to_owned(),
        Err(_) => "not run".to_owned(),
    }
}

/// The change, taken out of the workspace and put back when this is dropped: each file the agent
/// changed that is not a test is replaced by what the base held, or removed where the base held
/// none, after a copy of it was made to put back.
/// A file as it was: its text and its mode.
struct Was {
    bytes: Vec<u8>,
    mode: u32,
}

struct Swap<'a> {
    workspace: &'a Path,
    kept: Vec<(PathBuf, Option<Was>)>,
}

impl<'a> Swap<'a> {
    fn out(workspace: &'a Path, base: &str, files: &[&String]) -> Self {
        let mut swap = Swap {
            workspace,
            kept: Vec::new(),
        };
        for file in files {
            let path = workspace.join(file);
            // What is there, as a copy; a file that is not there (the agent removed it) is kept as
            // absent, and a link or a directory is left alone.
            let now = match fs::symlink_metadata(&path) {
                Ok(m) if m.file_type().is_file() => fs::read(&path).ok().map(|bytes| {
                    Some(Was {
                        bytes,
                        mode: m.permissions().mode(),
                    })
                }),
                Ok(_) => None,
                Err(_) => Some(None),
            };
            let Some(now) = now else { continue };
            swap.kept.push((path.clone(), now));
            match base_version(workspace, base, file) {
                Some(bytes) => {
                    let _ = fs::write(&path, bytes);
                }
                None => {
                    let _ = fs::remove_file(&path);
                }
            }
        }
        swap
    }
}

impl Drop for Swap<'_> {
    fn drop(&mut self) {
        for (path, content) in self.kept.drain(..) {
            match content {
                Some(Was { bytes, mode }) => {
                    if let Some(parent) = path.parent() {
                        let _ = fs::create_dir_all(parent);
                    }
                    // The mode comes back with the content: a script that was executable is.
                    let _ = fs::write(&path, bytes);
                    let _ = fs::set_permissions(&path, fs::Permissions::from_mode(mode));
                }
                None => {
                    let _ = fs::remove_file(&path);
                }
            }
        }
        let _ = self.workspace;
    }
}

/// What the base held at `file`, or none where it held nothing.
fn base_version(workspace: &Path, base: &str, file: &str) -> Option<Vec<u8>> {
    let output = std::process::Command::new("git")
        .args(["show", &format!("{base}:{file}")])
        .current_dir(workspace)
        .output()
        .ok()?;
    output.status.success().then_some(output.stdout)
}
