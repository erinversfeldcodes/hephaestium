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

/// How running one test file went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ran {
    Passed,
    Failed,
    TimedOut,
    NotRun,
}

impl Ran {
    /// As the description and the record say it.
    #[must_use]
    pub const fn words(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Failed => "failed",
            Self::TimedOut => "timed out",
            Self::NotRun => "not run",
        }
    }
}

/// What running a test without and with the change shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Proved {
    Proven,
    PassesOnBase,
    FailsOnChange,
    CouldNotRun,
}

impl Proved {
    /// What running a test on the base and on the change shows. A test that was not run on either
    /// shows nothing; one that fails or times out on the change fails what it is for; one that
    /// passes on the base proves nothing; one that fails on the base and passes on the change is
    /// the proof.
    #[must_use]
    pub const fn of(base: Ran, change: Ran) -> Self {
        match (base, change) {
            (Ran::NotRun, _) | (_, Ran::NotRun) => Self::CouldNotRun,
            (_, Ran::Failed | Ran::TimedOut) => Self::FailsOnChange,
            (Ran::Passed, Ran::Passed) => Self::PassesOnBase,
            (Ran::Failed | Ran::TimedOut, Ran::Passed) => Self::Proven,
        }
    }
}

/// One test, as it is written beside the record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proof {
    pub path: String,
    pub sha256: String,
    pub base: Ran,
    pub change: Ran,
    pub verdict: Proved,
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
            base: proof.base.words().to_owned(),
            change: proof.change.words().to_owned(),
            verdict: match proof.verdict {
                Proved::Proven => Verdict::Proven,
                Proved::PassesOnBase => Verdict::PassesOnBase,
                Proved::FailsOnChange => Verdict::FailsOnChange,
                Proved::CouldNotRun => Verdict::CouldNotRun,
            } as i32,
        })
        .collect()
}

/// Whether a file is a test: it is in a directory of tests, or named as one.
#[must_use]
pub fn is_test_file(path: &str) -> bool {
    let (directories, name) = path.rsplit_once('/').unwrap_or(("", path));
    directories
        .split('/')
        .any(|part| matches!(part, "tests" | "test" | "spec" | "__tests__"))
        || name.starts_with("test_")
        || ["_test.", ".test.", ".spec.", "_spec."]
            .iter()
            .any(|marker| name.contains(marker))
}

/// The component that owns a file, when it has a command for the tests of changed files.
fn tested_by<'a>(manifest: &'a Manifest, file: &str) -> Option<&'a Component> {
    let file = [file.to_owned()];
    manifest.components.values().find(|component| {
        component.test_changed.is_some()
            && gate::matches_any(&component.paths, &file).unwrap_or(false)
    })
}

/// A test file with the component whose command runs it.
struct Target<'a> {
    file: &'a str,
    component: &'a Component,
}

/// Run the check over what the agent changed since `base`, in `workspace`. The workspace is as
/// it was when this returns, or this says it could not be, and what could not be put back.
///
/// # Errors
///
/// When a file the check took out could not be put back: the workspace is then not the agent's
/// work, and nothing is to be delivered from it.
pub fn check(
    manifest: &Manifest,
    workspace: &Path,
    base: &str,
    changed: &[String],
    environment: &[(String, String)],
    notify: &dyn Fn(&str),
    tick: &mut Tick<'_>,
) -> Result<Found, String> {
    let (tests, code): (Vec<&str>, Vec<&str>) = changed
        .iter()
        .map(String::as_str)
        .partition(|file| is_test_file(file));
    let targets: Vec<Target<'_>> = tests
        .into_iter()
        .filter(|file| workspace.join(file).is_file())
        .filter_map(|file| tested_by(manifest, file).map(|component| Target { file, component }))
        .collect();
    if targets.is_empty() {
        let untested = code.iter().any(|file| tested_by(manifest, file).is_some());
        return Ok(Found {
            proofs: Vec::new(),
            untested,
        });
    }

    // With the change out and the tests in, run each test, then put the change back. Past the
    // bound, a test is not run, and says so.
    let began = std::time::Instant::now();
    let within = |at: usize| at < MOST_FILES && began.elapsed().as_secs() < MOST_SECONDS;
    let run = |at: usize, target: &Target<'_>, tick: &mut Tick<'_>| {
        if within(at) {
            run_one(manifest, workspace, target, environment, notify, tick)
        } else {
            Ran::NotRun
        }
    };
    let swapped = Swap::out(workspace, base, &code);
    let on_base: Vec<Ran> = targets
        .iter()
        .enumerate()
        .map(|(at, target)| run(at, target, tick))
        .collect();
    swapped.put_back()?;

    let proofs = targets
        .iter()
        .enumerate()
        .zip(on_base)
        .map(|((at, target), base)| {
            let change = if base == Ran::NotRun {
                Ran::NotRun
            } else {
                run(at, target, tick)
            };
            Proof {
                path: target.file.to_owned(),
                sha256: fs::read(workspace.join(target.file))
                    .map(|bytes| crate::stream::sha256_hex(&bytes))
                    .unwrap_or_default(),
                base,
                change,
                verdict: Proved::of(base, change),
            }
        })
        .collect();
    Ok(Found {
        proofs,
        untested: false,
    })
}

/// Run one test file through its component's command for the tests of changed files.
fn run_one(
    manifest: &Manifest,
    workspace: &Path,
    target: &Target<'_>,
    environment: &[(String, String)],
    notify: &dyn Fn(&str),
    tick: &mut Tick<'_>,
) -> Ran {
    let component = target.component;
    let Some(command) = &component.test_changed else {
        return Ran::NotRun;
    };
    let root = component.root.trim_end_matches('/');
    let relative = match root {
        "." | "" => target.file,
        _ => target
            .file
            .strip_prefix(&format!("{root}/"))
            .unwrap_or(target.file),
    };
    let mut words = command.clone();
    words.push(relative.to_owned());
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
            Outcome::Passed => Ran::Passed,
            Outcome::TimedOut => Ran::TimedOut,
            _ => Ran::Failed,
        },
        Err(_) => Ran::NotRun,
    }
}

/// A file as it was: its text and its mode.
struct Was {
    bytes: Vec<u8>,
    mode: u32,
}

/// The change, taken out of the workspace and put back with `put_back`, or when this is dropped:
/// each file the agent changed that is not a test is replaced by what the base held, or removed
/// where the base held none, after a copy of it was made to put back.
struct Swap {
    /// Each file, and what it was: absent when the agent had removed it.
    kept: Vec<(PathBuf, Option<Was>)>,
}

impl Swap {
    fn out(workspace: &Path, base: &str, files: &[&str]) -> Self {
        let mut swap = Self { kept: Vec::new() };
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

    /// Put every file back, and say each that could not be.
    fn put_back(mut self) -> Result<(), String> {
        let failed = self.restore();
        if failed.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "the red-first check could not put back {}, so the work is not as the agent left it",
                failed.join(", ")
            ))
        }
    }

    fn restore(&mut self) -> Vec<String> {
        let mut failed = Vec::new();
        for (path, content) in self.kept.drain(..) {
            let restored = match content {
                Some(Was { bytes, mode }) => {
                    if let Some(parent) = path.parent() {
                        let _ = fs::create_dir_all(parent);
                    }
                    // The mode comes back with the content: a script that was executable is.
                    fs::write(&path, bytes)
                        .and_then(|()| fs::set_permissions(&path, fs::Permissions::from_mode(mode)))
                }
                None => match fs::remove_file(&path) {
                    Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
                    _ => Ok(()),
                },
            };
            if restored.is_err() {
                failed.push(path.display().to_string());
            }
        }
        failed
    }
}

impl Drop for Swap {
    /// A panic between taking the change out and putting it back still puts it back.
    fn drop(&mut self) {
        let _ = self.restore();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_a_test_when_it_is_in_a_directory_of_tests_or_named_as_one() {
        for test in [
            "tests/a.rs",
            "web/tests/check.sh",
            "src/__tests__/a.ts",
            "pkg/spec/a_spec.rb",
            "test/helper.rb",
            "tests/common/mod.rs",
            "test_thing.py",
            "thing_test.go",
            "thing.test.ts",
            "thing.spec.ts",
            "thing_spec.rb",
        ] {
            assert!(is_test_file(test), "{test}");
        }
    }

    #[test]
    fn a_file_that_only_looks_like_a_test_is_not_one() {
        for code in [
            "src/latest.rs",
            "contest.py",
            "src/attestation.ts",
            "src/specs.rs",
            "testing/helper.rs",
            "lib/protest.ex",
            "README.md",
        ] {
            assert!(!is_test_file(code), "{code}");
        }
    }

    #[test]
    fn what_running_without_and_with_the_change_shows_is_each_of_the_four_cases() {
        use Proved::{CouldNotRun, FailsOnChange, PassesOnBase, Proven};
        use Ran::{Failed, NotRun, Passed, TimedOut};
        let expected = [
            (Failed, Passed, Proven),
            (TimedOut, Passed, Proven),
            (Passed, Passed, PassesOnBase),
            (Failed, Failed, FailsOnChange),
            (Passed, Failed, FailsOnChange),
            (Failed, TimedOut, FailsOnChange),
            (Passed, TimedOut, FailsOnChange),
            (NotRun, Passed, CouldNotRun),
            (Passed, NotRun, CouldNotRun),
            (NotRun, NotRun, CouldNotRun),
            (NotRun, Failed, CouldNotRun),
            (Failed, NotRun, CouldNotRun),
        ];
        for (base, change, proved) in expected {
            assert_eq!(Proved::of(base, change), proved, "{base:?} then {change:?}");
        }
    }

    #[test]
    fn a_verdict_is_what_the_record_and_the_description_say_it_is() {
        let found = Found {
            proofs: vec![Proof {
                path: "tests/a.rs".to_owned(),
                sha256: "x".to_owned(),
                base: Ran::TimedOut,
                change: Ran::Passed,
                verdict: Proved::Proven,
            }],
            untested: false,
        };

        let record = for_the_record(&found);

        assert_eq!(record[0].base, "timed out");
        assert_eq!(record[0].change, "passed");
        assert_eq!(record[0].verdict, Verdict::Proven as i32);
    }
}
