//! A replay of a corpus whose fixtures carry no manifest: the executor insists on one, so the
//! replay gives the run's starting commit a minimal default and leaves the corpus alone.
//!
//! The executors here are stand-ins, so this proves what the replay puts in the starting
//! repository, not what a real agent does with it.

mod common;

use std::fmt::Write as _;

use common::eval::{freeze, frozen_corpus, stand_in_executor};
use common::{Scratch, heph_in, stderr};

const MANIFEST: &str = ".athenaeum/manifest.toml";

fn s(path: &std::path::Path) -> String {
    path.to_string_lossy().into_owned()
}

fn replay(scratch: &Scratch, corpus: &std::path::Path, out: &std::path::Path) {
    let executor = stand_in_executor(&scratch.0.join("x"), 0.1, 1, "[]");
    let output = heph_in(
        &scratch.0,
        &[
            "eval",
            "replay",
            "--corpus",
            &s(corpus),
            "--arm",
            &format!("a=executor={}", executor.display()),
            "--budget-usd",
            "5",
            "--out",
            &s(out),
        ],
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
}

/// A file as the starting commit of a run holds it, or none when the commit has none.
fn committed(start: &std::path::Path, file: &str) -> Option<String> {
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(start)
        .args(["show", &format!("HEAD:{file}")])
        .output()
        .expect("git to run");
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

#[test]
fn a_fixture_with_no_manifest_is_replayed_with_a_default_one_and_the_corpus_is_not_touched() {
    let scratch = Scratch::new("eval-replay-manifest");
    let corpus = frozen_corpus(&scratch, "c", &["Make a"]);
    let frozen_before = scratch.read("c/frozen.toml");
    let out = scratch.0.join("out");

    replay(&scratch, &corpus, &out);

    let manifest = committed(&out.join("starts/e0-start"), MANIFEST)
        .expect("the run's starting commit holds a manifest");
    assert_eq!(manifest, heph::eval::corpus::DEFAULT_MANIFEST);
    assert!(
        !corpus.join("fixtures/e0/.athenaeum").exists(),
        "the frozen fixture gained nothing"
    );
    assert_eq!(scratch.read("c/frozen.toml"), frozen_before);
    let checked = heph_in(&scratch.0, &["eval", "corpus", "check", &s(&corpus)]);
    assert_eq!(checked.status.code(), Some(0), "{}", stderr(&checked));
}

#[test]
fn a_fixture_with_its_own_manifest_keeps_it() {
    let scratch = Scratch::new("eval-replay-own-manifest");
    let corpus = frozen_corpus(&scratch, "c", &["Make a"]);
    let own = "schema_version = 0\n\n[components.mine]\nroot = \"src\"\npaths = [\"src/**\"]\n";
    scratch.write("c/fixtures/e0/.athenaeum/manifest.toml", own);
    std::fs::remove_file(corpus.join("frozen.toml")).expect("to unfreeze a test corpus");
    freeze(&scratch, &corpus);
    let out = scratch.0.join("out");

    replay(&scratch, &corpus, &out);

    assert_eq!(
        committed(&out.join("starts/e0-start"), MANIFEST).as_deref(),
        Some(own)
    );
}

#[test]
fn an_entry_that_starts_from_a_repository_gets_the_default_only_where_the_commit_has_no_manifest() {
    let scratch = Scratch::new("eval-replay-source-manifest");
    let repo = common::eval::Repo::new(&scratch, "history");
    let bare = repo.commit(&[("a.txt", "one\n")], "bare", "2026-01-02T00:00:00Z");
    let own = "schema_version = 0\n\n[components.mine]\nroot = \".\"\npaths = [\"**\"]\n";
    let kept = repo.commit(
        &[(MANIFEST, own)],
        "with a manifest",
        "2026-01-03T00:00:00Z",
    );
    let mut text = String::from("schema_version = 0\nname = \"from-history\"\n");
    for (id, commit) in [("bare", &bare), ("kept", &kept)] {
        let _ = write!(
            text,
            "\n[[entry]]\nid = \"{id}\"\ntitle = \"Make {id}\"\nbody = \"b\"\nrepository = \"acme/widgets\"\nsource = \"../history\"\nbase_commit = \"{commit}\"\n"
        );
    }
    scratch.write("c/corpus.toml", &text);
    let corpus = scratch.0.join("c");
    freeze(&scratch, &corpus);
    let out = scratch.0.join("out");

    replay(&scratch, &corpus, &out);

    let start = |id: &str| out.join("starts").join(format!("{id}-manifest"));
    assert_eq!(
        committed(&start("bare"), MANIFEST).as_deref(),
        Some(heph::eval::corpus::DEFAULT_MANIFEST)
    );
    assert!(
        !start("kept").exists(),
        "a commit with a manifest is used as it is"
    );
    // The history the entries point at is not changed.
    assert_eq!(committed(&repo.path, MANIFEST).as_deref(), Some(own));
    assert_eq!(repo.head(), kept);
}
