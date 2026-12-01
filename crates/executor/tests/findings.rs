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
