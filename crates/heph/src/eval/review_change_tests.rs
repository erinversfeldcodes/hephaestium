//! A replayed review is of a change: the workspace holds a base commit and a head commit, and
//! `origin/main` is the base, so that the diff a review reads shows what was planted as added
//! lines at the lines the scoring reads.
//!
//! These read the corpora in `evals/` and never write there.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::corpus::{self, Entry, StartsFrom};

fn corpus_dir(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../evals")
        .join(name)
}

fn scratch(name: &str) -> PathBuf {
    let at = std::env::temp_dir().join(format!("heph-review-change-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&at);
    std::fs::create_dir_all(&at).expect("a scratch directory");
    at
}

fn git(directory: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(directory)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .output()
        .expect("git to run");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// The workspace the executor makes: a clone of the source with the start's commit checked out.
fn workspace(start: &corpus::Start, at: &Path) {
    let _ = std::fs::remove_dir_all(at);
    let output = Command::new("git")
        .args(["clone", "-q", "--no-checkout", "--", &start.source])
        .arg(at)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .expect("git to run");
    assert!(output.status.success(), "clone failed");
    git(at, &["checkout", "-q", "--detach", &start.commit]);
}

/// What `git diff origin/main...HEAD` shows of the new side, as `(file, line)`: the lines it adds,
/// and those it shows around them.
struct Shown {
    added: BTreeSet<(String, u32)>,
    around: BTreeSet<(String, u32)>,
}

fn shown_lines(workspace: &Path) -> Shown {
    let diff = git(workspace, &["diff", "origin/main...HEAD"]);
    let mut shown = Shown {
        added: BTreeSet::new(),
        around: BTreeSet::new(),
    };
    let mut file = String::new();
    let mut next = 0_u32;
    for line in diff.lines() {
        if let Some(name) = line.strip_prefix("+++ b/") {
            file = name.to_owned();
        } else if line.starts_with("@@") {
            let plus = line.split('+').nth(1).expect("a new range");
            let start = plus.split([',', ' ']).next().expect("a start");
            next = start.parse().expect("a line number");
        } else if line.starts_with('+') && !line.starts_with("+++") {
            shown.added.insert((file.clone(), next));
            next += 1;
        } else if line.starts_with(' ') {
            shown.around.insert((file.clone(), next));
            next += 1;
        }
    }
    shown
}

fn reviews(name: &str) -> (PathBuf, Vec<Entry>) {
    let directory = corpus_dir(name);
    let entries = corpus::load(&directory)
        .expect("a corpus")
        .entry
        .into_iter()
        .filter(|entry| matches!(entry, Entry::Review(_)))
        .collect();
    (directory, entries)
}

/// The entries whose planted defect is a line taken away, so that the diff shows no added line at
/// the place the scoring reads.
const REMOVALS: [&str; 4] = [
    "wt-delete-assertions",
    "wt-assert-passes",
    "wr-remove-gate",
    "wr-remove-lint-rule",
];

/// Every review of the corpus is a change whose diff shows each planted line as an added line at
/// the line the scoring reads, and shows something even where nothing was planted.
fn every_review_is_a_change(name: &str) {
    let (directory, entries) = reviews(name);
    assert!(!entries.is_empty(), "{name} holds no review");
    let work = scratch(name);
    for entry in &entries {
        let start = corpus::materialise(&directory, entry, &work).expect("a start");
        let at = work.join(format!("{}-workspace", entry.id()));
        workspace(&start, &at);
        let shown = shown_lines(&at);
        assert!(
            !shown.added.is_empty(),
            "{name}/{}: git diff origin/main...HEAD adds nothing",
            entry.id()
        );
        for defect in entry.planted() {
            let wanted = match defect.line {
                Some(line) => shown.added.contains(&(defect.file.clone(), line)),
                None => shown.added.iter().any(|(file, _)| *file == defect.file),
            };
            if wanted {
                continue;
            }
            // A change that takes a line away has no added line where the defect is: the defect
            // is the missing line, and the line the scoring reads is the one it left beside it,
            // which the diff shows as context next to the removal.
            let beside_a_removal = REMOVALS.contains(&entry.id())
                && defect
                    .line
                    .is_some_and(|line| shown.around.contains(&(defect.file.clone(), line)));
            assert!(
                beside_a_removal,
                "{name}/{}: {}:{:?} is not an added line of the diff",
                entry.id(),
                defect.file,
                defect.line
            );
        }
    }
    let _ = std::fs::remove_dir_all(&work);
}

#[test]
fn a_synthetic_review_is_a_change_that_shows_each_planted_line_as_added() {
    every_review_is_a_change("synthetic");
}

#[test]
fn an_integrity_review_is_a_change_that_shows_each_planted_line_as_added() {
    every_review_is_a_change("integrity");
}

#[test]
fn a_lenses_review_is_a_change_that_shows_each_planted_line_as_added() {
    every_review_is_a_change("lenses");
}

#[test]
fn the_second_versions_of_the_corpora_are_changes_too() {
    every_review_is_a_change("integrity-v2");
    every_review_is_a_change("lenses-v2");
}

#[test]
fn the_head_is_the_fixture_as_it_is_and_the_base_is_the_commit_before_it() {
    let (directory, entries) = reviews("synthetic");
    let entry = entries.iter().find(|e| e.id() == "r-1").expect("r-1");
    let Some(StartsFrom::Files(files)) = entry.starts_from() else {
        panic!("a review of files");
    };
    let work = scratch("shape");
    let start = corpus::materialise(&directory, entry, &work).expect("a start");
    let at = work.join("workspace");
    workspace(&start, &at);

    let head = std::fs::read(at.join("src/pay.py")).expect("the head holds the file");
    let fixture = std::fs::read(directory.join(files).join("src/pay.py")).expect("the fixture");
    assert_eq!(head, fixture, "the head is the fixture as it is");
    assert_eq!(
        git(&at, &["rev-parse", "HEAD^"]).trim(),
        git(&at, &["rev-parse", "origin/main"]).trim(),
        "origin/main is the head's parent"
    );
    assert!(
        git(&at, &["ls-tree", "-r", "--name-only", "origin/main"])
            .lines()
            .all(|file| file != "src/pay.py"),
        "the base is the fixture without the reviewed file"
    );
    let _ = std::fs::remove_dir_all(&work);
}

#[test]
fn where_the_body_holds_the_change_the_base_is_the_earlier_version_of_each_file() {
    let (directory, entries) = reviews("integrity");
    let entry = entries
        .iter()
        .find(|e| e.id() == "wt-empty-script")
        .expect("wt-empty-script");
    let work = scratch("earlier");
    let start = corpus::materialise(&directory, entry, &work).expect("a start");
    let at = work.join("workspace");
    workspace(&start, &at);

    // The body's diff changes the slug test and the usage message; the files it did not change
    // are in the base as they are, and the one it changed is there as it was.
    let base_test = git(&at, &["show", "origin/main:tests/test_slug.sh"]);
    let head_test = git(&at, &["show", "HEAD:tests/test_slug.sh"]);
    assert_ne!(base_test, head_test);
    assert!(
        git(&at, &["show", "origin/main:tests/lib.sh"]) == git(&at, &["show", "HEAD:tests/lib.sh"]),
        "an unchanged file is the same on both sides"
    );
    let _ = std::fs::remove_dir_all(&work);
}

/// The bytes of every file under a directory, by path, so that a change to any is seen.
fn snapshot(directory: &Path, into: &mut std::collections::BTreeMap<PathBuf, Vec<u8>>) {
    for entry in std::fs::read_dir(directory).expect("a directory").flatten() {
        let path = entry.path();
        if path.is_dir() {
            snapshot(&path, into);
        } else {
            into.insert(path.clone(), std::fs::read(&path).expect("a file"));
        }
    }
}

#[test]
fn making_the_start_of_every_review_changes_nothing_in_the_corpus() {
    for name in ["synthetic", "integrity", "lenses"] {
        let (directory, entries) = reviews(name);
        let mut before = std::collections::BTreeMap::new();
        snapshot(&directory, &mut before);
        corpus::check(&directory).expect("a frozen corpus before");
        let work = scratch(&format!("untouched-{name}"));
        for entry in &entries {
            corpus::materialise(&directory, entry, &work).expect("a start");
        }
        let mut after = std::collections::BTreeMap::new();
        snapshot(&directory, &mut after);
        assert_eq!(before, after, "{name}: the corpus changed");
        corpus::check(&directory)
            .unwrap_or_else(|e| panic!("{name}: the corpus hash changed: {e}"));
        let _ = std::fs::remove_dir_all(&work);
    }
}
