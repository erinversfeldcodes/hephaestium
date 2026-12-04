//! What is taken from the file an agent leaves of how it answered each finding.

use std::path::PathBuf;

use executor::findings;

const FINDING: &str = "spec review: Item 4 is not done";

/// A workspace holding `written` as the agent's accounts.
fn workspace(name: &str, written: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("heph-findings-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&path).expect("a directory");
    std::fs::write(path.join(findings::FILE), written).expect("a file");
    path
}

fn missing(name: &str, written: &str) {
    let at = workspace(name, written);
    let read = findings::read(&at, &[FINDING.to_owned()]);
    // A directory left behind is in the system's temporary directory.
    let _ = std::fs::remove_dir_all(&at);
    assert_eq!(read.expect_err(name), [FINDING.to_owned()], "{name}");
}

#[test]
fn an_account_that_says_only_what_changed_or_only_what_shows_it_is_no_account() {
    missing(
        "changed-only",
        &format!(r#"[{{"finding":"{FINDING}","changed":"added it"}}]"#),
    );
    missing(
        "evidence-only",
        &format!(r#"[{{"finding":"{FINDING}","evidence":"a test"}}]"#),
    );
    missing(
        "blank",
        &format!(r#"[{{"finding":"{FINDING}","changed":"  ","evidence":"a test"}}]"#),
    );
}

#[test]
fn a_file_that_is_not_a_list_of_accounts_accounts_for_nothing() {
    missing("not-json", "I did it all");
    missing(
        "not-a-list",
        &format!(r#"{{"finding":"{FINDING}","changed":"a","evidence":"b"}}"#),
    );
    missing("another", r#"[{"finding":"something else","cannot":"no"}]"#);
}

fn accounted(
    name: &str,
    written: &str,
    expected: &[&str],
) -> Result<Vec<contracts::v1alpha1::FindingAccount>, Vec<String>> {
    let at = workspace(name, written);
    let expected: Vec<String> = expected.iter().map(|name| (*name).to_owned()).collect();
    let read = findings::read(&at, &expected);
    let _ = std::fs::remove_dir_all(&at);
    read
}

#[test]
fn an_account_of_what_changed_and_what_shows_it_is_taken_as_written() {
    let read = accounted(
        "whole",
        &format!(r#"[{{"finding":"{FINDING}","changed":" added it ","evidence":"the test `a`"}}]"#),
        &[FINDING],
    )
    .expect("an account");

    assert_eq!(read.len(), 1);
    assert_eq!(read[0].finding, FINDING);
    assert_eq!(read[0].changed, "added it", "trimmed");
    assert_eq!(read[0].evidence, "the test `a`");
    assert_eq!(read[0].cannot, "");
}

#[test]
fn a_reason_it_cannot_be_met_is_an_account_on_its_own() {
    let read = accounted(
        "cannot",
        &format!(r#"[{{"finding":"{FINDING}","cannot":"it needs the production database"}}]"#),
        &[FINDING],
    )
    .expect("an account");

    assert_eq!(read[0].cannot, "it needs the production database");
    assert_eq!(
        (read[0].changed.as_str(), read[0].evidence.as_str()),
        ("", "")
    );
}

#[test]
fn of_two_findings_the_one_with_no_account_is_the_one_named() {
    let other = "lens review: another";
    let written = format!(
        r#"[{{"finding":"{FINDING}","changed":"a","evidence":"b"}},{{"finding":"{other}","changed":"a"}}]"#
    );

    let missing = accounted("two", &written, &[FINDING, other]).expect_err("one is missing");

    assert_eq!(missing, [other.to_owned()]);
}

#[test]
fn an_account_is_found_by_its_name_whatever_surrounds_it_and_whatever_else_is_in_the_file() {
    let written = format!(
        r#"[{{"finding":"unrelated","cannot":"x"}},{{"finding":"  {FINDING} ","changed":"a","evidence":"b"}},{{"finding":"{FINDING}","cannot":"later duplicate"}}]"#
    );

    let read = accounted("surrounded", &written, &[FINDING]).expect("an account");

    assert_eq!(read.len(), 1);
    assert_eq!(
        read[0].changed, "a",
        "the first that matches is the one taken"
    );
}
