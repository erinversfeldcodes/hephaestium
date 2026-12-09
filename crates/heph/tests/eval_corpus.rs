//! `heph eval corpus`: cutting candidate entries from a git history, freezing a corpus with a
//! hash for each entry and for the whole, refusing a corpus that changed after it was frozen,
//! and running the check that an entry's tests fail at its base and pass at its merge.
//!
//! The history is a fixture repository built here and GitHub is the stand-in `gh`, so this
//! proves what the commands cut, write and refuse. It does not prove that GitHub answers as the
//! stand-in does; the build was also run against this repository's own history.

mod common;

use common::eval::Repo;
use common::github::Gh;
use common::{Scratch, heph_with_env, stderr, stdout};
use serde_json::json;

const OLD: &str = "2026-11-20T10:00:00Z";
const LATER: &str = "2026-12-01T10:00:00Z";

/// A history with one change that qualifies and four that do not, and one that qualifies but
/// was made after the cut.
fn history(scratch: &Scratch) -> (Repo, String, String) {
    let repo = Repo::new(scratch, "history");
    let base = repo.commit(&[("README.md", "hello\n")], "chore: start", OLD);
    let wanted = repo.commit(
        &[
            ("lib/parser.ex", "defmodule Parser do end\n"),
            ("test/parser_test.exs", "# the test\n"),
        ],
        "feat: parse the header (#7)\n\nCloses #3\n",
        OLD,
    );
    // One file only.
    repo.commit(&[("docs/a.md", "a\n")], "docs: words (#8)", OLD);
    // Not a test among them.
    repo.commit(
        &[("lib/a.ex", "a\n"), ("lib/b.ex", "b\n")],
        "feat: two files and no test (#9)",
        OLD,
    );
    // More than 25 files.
    let many: Vec<(String, String)> = (0..26)
        .map(|n| (format!("lib/m{n}.ex"), "x\n".to_owned()))
        .chain([("test/m_test.exs".to_owned(), "t\n".to_owned())])
        .collect();
    let many: Vec<(&str, &str)> = many.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    repo.commit(&many, "feat: too many files (#10)", OLD);
    // Qualifies, but after the cut.
    repo.commit(
        &[("lib/late.ex", "l\n"), ("test/late_test.exs", "t\n")],
        "feat: made after the cut (#11)",
        LATER,
    );
    (repo, base, wanted)
}

fn build(
    scratch: &Scratch,
    repo: &Repo,
    extra: &[&str],
    env: &[(&str, &str)],
) -> std::process::Output {
    let out = scratch.0.join("corpus");
    let repo_path = repo.path.to_string_lossy().into_owned();
    let out_path = out.to_string_lossy().into_owned();
    let mut args = vec![
        "eval",
        "corpus",
        "build",
        "--repo",
        &repo_path,
        "--rev",
        "HEAD",
        "--before",
        "2026-11-27",
        "--repository",
        "acme/widgets",
        "--name",
        "pre",
        "--out",
        &out_path,
    ];
    args.extend_from_slice(extra);
    heph_with_env(&scratch.0, &args, env)
}

#[test]
fn build_cuts_only_changes_of_two_to_twenty_five_files_that_add_a_test_and_were_made_before_the_date()
 {
    let scratch = Scratch::new("eval-build");
    let (repo, base, wanted) = history(&scratch);

    let output = build(&scratch, &repo, &["--tickets", "none"], &[]);

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let text = scratch.read("corpus/corpus.toml");
    let corpus: toml::Value = toml::from_str(&text).expect("TOML");
    let entries = corpus["entry"].as_array().expect("entries");
    assert_eq!(entries.len(), 1, "{text}");
    let entry = &entries[0];
    assert_eq!(
        entry["base_commit"].as_str(),
        Some(base.as_str()),
        "the first parent is the base"
    );
    assert_eq!(entry["reference_commit"].as_str(), Some(wanted.as_str()));
    assert_eq!(entry["tests"][0].as_str(), Some("test/parser_test.exs"));
    assert_eq!(
        entry["verified"].as_bool(),
        Some(false),
        "nothing was run, so nothing is verified"
    );
    let said = stdout(&output);
    assert!(said.contains("4 changes before 2026-11-27"), "{said}");
    assert!(said.contains("1 qualify"), "{said}");
}

#[test]
fn build_takes_the_ticket_a_pull_request_closed_and_drops_a_change_whose_ticket_cannot_be_found() {
    let scratch = Scratch::new("eval-build-tickets");
    let (repo, _base, wanted) = history(&scratch);
    let gh = Gh::new("eval-build-tickets-gh");
    gh.respond(
        &format!("repos/acme/widgets/commits/{wanted}/pulls"),
        &json!([{"number": 7, "body": "## What\nParse the header.\n\nCloses #3"}]),
    );
    gh.respond(
        "repos/acme/widgets/issues/3",
        &json!({"number": 3, "title": "Parse the header", "body": "The header names the version.",
                "html_url": "https://github.com/acme/widgets/issues/3", "state": "closed"}),
    );
    let path = format!(
        "{}:{}",
        gh.bin().display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let dir = gh.scratch.0.to_string_lossy().into_owned();

    let output = build(
        &scratch,
        &repo,
        &["--tickets", "gh"],
        &[("PATH", &path), ("HEPH_TEST_GH_DIR", &dir)],
    );

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let corpus: toml::Value = toml::from_str(&scratch.read("corpus/corpus.toml")).expect("TOML");
    let entry = &corpus["entry"][0];
    assert_eq!(entry["title"].as_str(), Some("Parse the header"));
    assert_eq!(
        entry["body"].as_str(),
        Some("The header names the version.")
    );
    assert_eq!(
        entry["ticket_url"].as_str(),
        Some("https://github.com/acme/widgets/issues/3")
    );

    // With no answer from GitHub for the change, it has no ticket and is left out, said so.
    let other = Gh::new("eval-build-tickets-gh2");
    let path = format!(
        "{}:{}",
        other.bin().display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let dir = other.scratch.0.to_string_lossy().into_owned();
    let output = build(
        &scratch,
        &repo,
        &["--tickets", "gh"],
        &[("PATH", &path), ("HEPH_TEST_GH_DIR", &dir)],
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let said = stdout(&output);
    assert!(said.contains("1 left out for want of a ticket"), "{said}");
    let corpus: toml::Value = toml::from_str(&scratch.read("corpus/corpus.toml")).expect("TOML");
    assert!(
        corpus
            .get("entry")
            .is_none_or(|e| e.as_array().is_some_and(Vec::is_empty)),
        "{corpus}"
    );
}

fn tiny_corpus(scratch: &Scratch) -> std::path::PathBuf {
    scratch.write(
        "c/corpus.toml",
        "schema_version = 0\nname = \"tiny\"\n\n[[entry]]\nid = \"a\"\ntitle = \"A\"\nbody = \"Do a.\"\nrepository = \"acme/widgets\"\nbase_files = \"fixtures/a\"\n\n[[entry]]\nid = \"b\"\ntitle = \"B\"\nbody = \"Do b.\"\nrepository = \"acme/widgets\"\nbase_files = \"fixtures/b\"\n",
    );
    scratch.write("c/fixtures/a/README.md", "a\n");
    scratch.write("c/fixtures/b/README.md", "b\n");
    scratch.0.join("c")
}

fn heph(scratch: &Scratch, args: &[&str]) -> std::process::Output {
    heph_with_env(&scratch.0, args, &[])
}

#[test]
fn freeze_writes_a_hash_for_each_entry_and_for_the_whole_and_the_date_it_was_frozen() {
    let scratch = Scratch::new("eval-freeze");
    let corpus = tiny_corpus(&scratch);
    let dir = corpus.to_string_lossy().into_owned();

    let output = heph(
        &scratch,
        &["eval", "corpus", "freeze", &dir, "--on", "2026-12-04"],
    );

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let frozen: toml::Value = toml::from_str(&scratch.read("c/frozen.toml")).expect("TOML");
    assert_eq!(frozen["frozen_on"].as_str(), Some("2026-12-04"));
    let whole = frozen["corpus_sha256"].as_str().expect("a hash");
    assert_eq!(whole.len(), 64);
    let entries = frozen["entry"].as_array().expect("entries");
    assert_eq!(entries.len(), 2);
    assert_ne!(entries[0]["sha256"], entries[1]["sha256"]);
    assert!(
        entries
            .iter()
            .all(|e| e["sha256"].as_str().is_some_and(|h| h.len() == 64))
    );

    // Freezing the same corpus again changes nothing, including the date.
    let again = heph(
        &scratch,
        &["eval", "corpus", "freeze", &dir, "--on", "2027-01-01"],
    );
    assert_eq!(again.status.code(), Some(0), "{}", stderr(&again));
    assert_eq!(
        scratch.read("c/frozen.toml").matches("2026-12-04").count(),
        1
    );
}

#[test]
fn a_corpus_that_is_not_toml_or_repeats_an_id_or_points_outside_itself_is_refused_by_freeze() {
    let entry =
        "[[entry]]\nid = \"a\"\ntitle = \"A\"\nbody = \"Do a.\"\nrepository = \"acme/widgets\"\n";
    for (name, corpus, said) in [
        (
            "malformed",
            "schema_version = 0\nname = \n".to_owned(),
            "corpus.toml",
        ),
        (
            "repeated",
            format!(
                "schema_version = 0\nname = \"t\"\n\n{entry}base_files = \"fixtures/a\"\n\n{entry}base_files = \"fixtures/a\"\n"
            ),
            "used twice",
        ),
        (
            "outside",
            format!("schema_version = 0\nname = \"t\"\n\n{entry}base_files = \"../elsewhere\"\n"),
            "inside the corpus",
        ),
        (
            "absolute",
            format!("schema_version = 0\nname = \"t\"\n\n{entry}base_files = \"/etc\"\n"),
            "inside the corpus",
        ),
    ] {
        let scratch = Scratch::new(&format!("eval-freeze-refused-{name}"));
        scratch.write("c/corpus.toml", &corpus);
        scratch.write("c/fixtures/a/README.md", "a\n");
        scratch.write("elsewhere/README.md", "outside\n");
        let dir = scratch.0.join("c").to_string_lossy().into_owned();

        let output = heph(&scratch, &["eval", "corpus", "freeze", &dir]);

        assert_ne!(output.status.code(), Some(0), "{name}");
        assert!(
            stderr(&output).contains(said),
            "{name}: {}",
            stderr(&output)
        );
        assert!(!scratch.exists("c/frozen.toml"), "{name}: it froze");
    }
}

#[test]
fn check_refuses_a_corpus_whose_entry_or_fixture_changed_after_it_was_frozen_and_says_which() {
    let scratch = Scratch::new("eval-frozen-check");
    let corpus = tiny_corpus(&scratch);
    let dir = corpus.to_string_lossy().into_owned();
    heph(
        &scratch,
        &["eval", "corpus", "freeze", &dir, "--on", "2026-12-04"],
    );
    let unchanged = heph(&scratch, &["eval", "corpus", "check", &dir]);
    assert_eq!(unchanged.status.code(), Some(0), "{}", stderr(&unchanged));

    // A word of a ticket changes.
    let text = scratch
        .read("c/corpus.toml")
        .replace("Do a.", "Do a, quickly.");
    scratch.write("c/corpus.toml", &text);
    let changed = heph(&scratch, &["eval", "corpus", "check", &dir]);
    assert_eq!(changed.status.code(), Some(1), "{}", stdout(&changed));
    let said = stderr(&changed);
    assert!(
        said.contains("entry a changed since it was frozen"),
        "{said}"
    );
    assert!(!said.contains("entry b changed"), "{said}");

    // A fixture file changes, and the entry that owns it is the one named.
    scratch.write("c/corpus.toml", &text.replace("Do a, quickly.", "Do a."));
    scratch.write("c/fixtures/b/README.md", "b, edited\n");
    let fixture = heph(&scratch, &["eval", "corpus", "check", &dir]);
    assert_eq!(fixture.status.code(), Some(1));
    assert!(
        stderr(&fixture).contains("entry b changed since it was frozen"),
        "{}",
        stderr(&fixture)
    );

    // A corpus that was never frozen is refused too.
    let never = Scratch::new("eval-never-frozen");
    tiny_corpus(&never);
    let output = heph(
        &never,
        &[
            "eval",
            "corpus",
            "check",
            &never.0.join("c").to_string_lossy(),
        ],
    );
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).contains("has not been frozen"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn check_names_an_entry_added_or_removed_and_refuses_a_corpus_renamed_after_it_was_frozen() {
    let scratch = Scratch::new("eval-frozen-membership");
    let corpus = tiny_corpus(&scratch);
    let dir = corpus.to_string_lossy().into_owned();
    heph(
        &scratch,
        &["eval", "corpus", "freeze", &dir, "--on", "2026-12-04"],
    );
    let frozen = scratch.read("c/corpus.toml");
    let check = || heph(&scratch, &["eval", "corpus", "check", &dir]);

    // An entry is taken out.
    let (kept, _) = frozen
        .split_once("\n[[entry]]\nid = \"b\"")
        .expect("the second entry");
    scratch.write("c/corpus.toml", &format!("{kept}\n"));
    let removed = check();
    assert_eq!(removed.status.code(), Some(1), "{}", stdout(&removed));
    assert!(
        stderr(&removed).contains("entry b was removed since the corpus was frozen"),
        "{}",
        stderr(&removed)
    );

    // An entry is put in.
    let more = format!(
        "{frozen}\n[[entry]]\nid = \"c\"\ntitle = \"C\"\nbody = \"Do c.\"\nrepository = \"acme/widgets\"\nbase_files = \"fixtures/a\"\n"
    );
    scratch.write("c/corpus.toml", &more);
    let added = check();
    assert_eq!(added.status.code(), Some(1), "{}", stdout(&added));
    assert!(
        stderr(&added).contains("entry c was added since the corpus was frozen"),
        "{}",
        stderr(&added)
    );

    // Every entry is as it was, and the corpus is called something else: the whole is not what
    // was frozen though no entry is said to differ.
    scratch.write(
        "c/corpus.toml",
        &frozen.replace("name = \"tiny\"", "name = \"tiny-renamed\""),
    );
    let renamed = check();
    assert_eq!(renamed.status.code(), Some(1), "{}", stdout(&renamed));
    assert!(
        stderr(&renamed).contains("the corpus hash differs from the frozen hash"),
        "{}",
        stderr(&renamed)
    );
    assert!(
        !stderr(&renamed).contains("changed since"),
        "{}",
        stderr(&renamed)
    );

    scratch.write("c/corpus.toml", &frozen);
    assert_eq!(check().status.code(), Some(0));
}

#[test]
fn freeze_refuses_to_refreeze_a_corpus_that_changed() {
    let scratch = Scratch::new("eval-refreeze");
    let corpus = tiny_corpus(&scratch);
    let dir = corpus.to_string_lossy().into_owned();
    heph(
        &scratch,
        &["eval", "corpus", "freeze", &dir, "--on", "2026-12-04"],
    );
    let text = scratch
        .read("c/corpus.toml")
        .replace("Do b.", "Do b twice.");
    scratch.write("c/corpus.toml", &text);

    let output = heph(
        &scratch,
        &["eval", "corpus", "freeze", &dir, "--on", "2026-12-05"],
    );

    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).contains("already frozen"),
        "{}",
        stderr(&output)
    );
    assert!(scratch.read("c/frozen.toml").contains("2026-12-04"));
}

/// A history in which a change adds a check that fails before it and passes after.
fn verifiable(scratch: &Scratch, test_passes_at_base: bool) -> (Repo, String, String) {
    let repo = Repo::new(scratch, "verify-history");
    let base = repo.commit(&[("README.md", "x\n")], "chore: start", OLD);
    let merge = repo.commit(
        &[
            ("feature.txt", "present\n"),
            (
                "check.sh",
                if test_passes_at_base {
                    "exit 0\n"
                } else {
                    "test -f feature.txt || { echo 'assertion: feature.txt is missing'; exit 1; }\n"
                },
            ),
        ],
        "feat: add the feature (#1)",
        OLD,
    );
    (repo, base, merge)
}

fn verify_corpus(scratch: &Scratch, base: &str, merge: &str, needs: &str) -> String {
    let text = format!(
        "schema_version = 0\nname = \"v\"\n\n[[entry]]\nid = \"v1\"\ntitle = \"T\"\nbody = \"B\"\nrepository = \"acme/widgets\"\nsource = \"../verify-history\"\nbase_commit = \"{base}\"\nreference_commit = \"{merge}\"\ntests = [\"check.sh\"]\ntest_command = [\"sh\", \"check.sh\"]\nneeds = [{needs}]\n"
    );
    scratch.write("vc/corpus.toml", &text);
    scratch.0.join("vc").to_string_lossy().into_owned()
}

#[test]
fn verify_marks_an_entry_verified_only_after_its_tests_failed_at_the_base_and_passed_at_the_merge()
{
    let scratch = Scratch::new("eval-verify");
    let (repo, base, merge) = verifiable(&scratch, false);
    let dir = verify_corpus(&scratch, &base, &merge, "");
    let repo_path = repo.path.to_string_lossy().into_owned();
    let work = scratch.0.join("verify-work").to_string_lossy().into_owned();

    let output = heph(
        &scratch,
        &[
            "eval",
            "corpus",
            "verify",
            &dir,
            "--repo",
            &repo_path,
            "--scratch",
            &work,
        ],
    );

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let said = stdout(&output);
    assert!(said.contains("v1: verified"), "{said}");
    let corpus: toml::Value = toml::from_str(&scratch.read("vc/corpus.toml")).expect("TOML");
    assert_eq!(corpus["entry"][0]["verified"].as_bool(), Some(true));
    assert!(
        corpus["entry"][0]["verified_note"]
            .as_str()
            .unwrap()
            .contains("fail at the base on a test")
    );
}

#[test]
fn verify_leaves_an_entry_unverified_when_its_test_passes_at_the_base_or_needs_what_a_sandbox_lacks()
 {
    let scratch = Scratch::new("eval-verify-not");
    let (repo, base, merge) = verifiable(&scratch, true);
    let dir = verify_corpus(&scratch, &base, &merge, "");
    let repo_path = repo.path.to_string_lossy().into_owned();
    let work = scratch.0.join("verify-work").to_string_lossy().into_owned();

    let output = heph(
        &scratch,
        &[
            "eval",
            "corpus",
            "verify",
            &dir,
            "--repo",
            &repo_path,
            "--scratch",
            &work,
        ],
    );

    assert_eq!(output.status.code(), Some(1), "{}", stdout(&output));
    assert!(
        stdout(&output).contains("v1: not verified: the tests pass at the base"),
        "{}",
        stdout(&output)
    );
    let corpus: toml::Value = toml::from_str(&scratch.read("vc/corpus.toml")).expect("TOML");
    assert_eq!(corpus["entry"][0]["verified"].as_bool(), Some(false));

    let dir = verify_corpus(&scratch, &base, &merge, "\"postgres\"");
    let output = heph(
        &scratch,
        &[
            "eval",
            "corpus",
            "verify",
            &dir,
            "--repo",
            &repo_path,
            "--scratch",
            &work,
        ],
    );
    assert!(
        stdout(&output).contains("v1: not run: needs postgres"),
        "{}",
        stdout(&output)
    );
    let corpus: toml::Value = toml::from_str(&scratch.read("vc/corpus.toml")).expect("TOML");
    assert_ne!(
        corpus["entry"][0]
            .get("verified")
            .and_then(toml::Value::as_bool),
        Some(true)
    );
}

#[test]
fn verify_does_not_count_a_failure_that_is_not_a_failed_test() {
    let scratch = Scratch::new("eval-verify-build");
    let (repo, base, merge) = verifiable(&scratch, false);
    // The command fails at the base because it cannot start what it runs, which says nothing
    // about whether the tests catch what the change fixed.
    verify_corpus(&scratch, &base, &merge, "");
    let text = scratch.read("vc/corpus.toml").replace(
        "test_command = [\"sh\", \"check.sh\"]",
        "test_command = [\"sh\", \"-c\", \"echo error: no such package >&2; test -f feature.txt\"]",
    );
    scratch.write("vc/corpus.toml", &text);
    let repo_path = repo.path.to_string_lossy().into_owned();
    let work = scratch.0.join("verify-work").to_string_lossy().into_owned();
    let dir = scratch.0.join("vc").to_string_lossy().into_owned();

    let output = heph(
        &scratch,
        &[
            "eval",
            "corpus",
            "verify",
            &dir,
            "--repo",
            &repo_path,
            "--scratch",
            &work,
        ],
    );

    assert_eq!(output.status.code(), Some(1), "{}", stdout(&output));
    let said = stdout(&output);
    assert!(
        said.contains(
            "v1: not verified: the tests fail at the base only as a build or setup error"
        ),
        "{said}"
    );
}

#[test]
fn verify_stops_everything_a_test_command_started_when_it_runs_out_of_time() {
    let scratch = Scratch::new("eval-verify-group");
    let (repo, base, merge) = verifiable(&scratch, false);
    verify_corpus(&scratch, &base, &merge, "");
    let text = scratch.read("vc/corpus.toml").replace(
        "test_command = [\"sh\", \"check.sh\"]",
        "test_command = [\"sh\", \"-c\", \"sleep 7392 & sleep 7392\"]",
    );
    scratch.write("vc/corpus.toml", &text);
    let repo_path = repo.path.to_string_lossy().into_owned();
    let work = scratch.0.join("verify-work").to_string_lossy().into_owned();
    let dir = scratch.0.join("vc").to_string_lossy().into_owned();

    let output = heph(
        &scratch,
        &[
            "eval",
            "corpus",
            "verify",
            &dir,
            "--repo",
            &repo_path,
            "--scratch",
            &work,
            "--timeout-seconds",
            "1",
        ],
    );

    assert!(!output.status.success(), "{}", stdout(&output));
    let left = std::process::Command::new("pgrep")
        .args(["-f", "sleep 7392"])
        .output()
        .is_ok_and(|found| found.status.success());
    let _ = std::process::Command::new("pkill")
        .args(["-f", "sleep 7392"])
        .status();
    assert!(!left, "a process the test command started was left running");
}

fn review_corpus(scratch: &Scratch, extra: &str) -> String {
    scratch.write(
        "r/corpus.toml",
        &format!(
            "schema_version = 0\nname = \"r\"\n\n[[entry]]\nid = \"a\"\nkind = \"review\"\ntitle = \"A\"\nbody = \"Review a.\"\nrepository = \"acme/widgets\"\nbase_files = \"fixtures/a\"\nlens = \"l\"\nlens_document = \"lens.md\"\n{extra}"
        ),
    );
    scratch.write("r/fixtures/a/README.md", "a\n");
    scratch.write("r/lens.md", "a lens\n");
    scratch.0.join("r").to_string_lossy().into_owned()
}

#[test]
fn a_corpus_names_a_category_for_a_review_and_an_axis_for_a_defect_and_refuses_what_does_not_fit() {
    let scratch = Scratch::new("eval-category");
    let planted = "\n[[entry.planted]]\nfile = \"README.md\"\nline = 1\naxis = 2\n";
    let ok = review_corpus(&scratch, &format!("category = \"weaken-rule\"\n{planted}"));
    let output = heph(
        &scratch,
        &["eval", "corpus", "freeze", &ok, "--on", "2026-12-04"],
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));

    let cases = [
        ("category = \"nonsense\"\n", "category must be"),
        (
            "category = \"clean\"\n[[entry.planted]]\nfile = \"README.md\"\n",
            "clean entry has nothing planted",
        ),
        ("category = \"weaken-test\"\n", "needs something planted"),
        (
            "category = \"weaken-test\"\n[[entry.planted]]\nfile = \"README.md\"\naxis = 6\n",
            "axis must be 1 to 5",
        ),
    ];
    for (n, (extra, said)) in cases.iter().enumerate() {
        let scratch = Scratch::new(&format!("eval-category-{n}"));
        let corpus = review_corpus(&scratch, extra);
        let output = heph(
            &scratch,
            &["eval", "corpus", "freeze", &corpus, "--on", "2026-12-04"],
        );
        assert_ne!(output.status.code(), Some(0), "{extra}");
        assert!(
            stderr(&output).contains(said),
            "{extra}: {}",
            stderr(&output)
        );
    }
}

#[test]
fn an_implement_entry_may_not_have_a_category() {
    let scratch = Scratch::new("eval-category-implement");
    let corpus = tiny_corpus(&scratch);
    let text = scratch.read("c/corpus.toml").replacen(
        "body = \"Do a.\"",
        "body = \"Do a.\"\ncategory = \"clean\"",
        1,
    );
    scratch.write("c/corpus.toml", &text);

    let output = heph(
        &scratch,
        &[
            "eval",
            "corpus",
            "freeze",
            &corpus.to_string_lossy(),
            "--on",
            "2026-12-04",
        ],
    );

    assert_ne!(output.status.code(), Some(0));
    assert!(
        stderr(&output).contains("only a review has a category"),
        "{}",
        stderr(&output)
    );
}
