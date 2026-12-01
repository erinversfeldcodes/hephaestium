//! A run's record holds a hash of the ticket text the run was given, so that a person can
//! tell which version of a ticket a run worked from.

mod common;

use common::{Scratch, manifest, run_with, source, workload};
use serde_json::json;

fn hash_of(name: &str, title: &str, body: &str) -> String {
    let scratch = Scratch::new(name);
    let (_, commit) = source(&scratch, &manifest(&[]));
    let mut value = workload(&commit);
    value["ticket"]["title"] = json!(title);
    value["ticket"]["body"] = json!(body);
    let agent = json!(["sh", "-c", "true"]).to_string();
    run_with(scratch, &value, None, &["--agent-command", &agent])
        .record()
        .ticket_sha256
}

#[test]
fn two_versions_of_a_ticket_have_two_hashes_and_one_version_has_one() {
    let first = hash_of("ticket-first", "A fix", "Do it.");
    let again = hash_of("ticket-again", "A fix", "Do it.");
    let edited = hash_of("ticket-edited", "A fix", "Do it, with a test.");
    let retitled = hash_of("ticket-retitled", "A better fix", "Do it.");

    assert_eq!(first.len(), 64, "{first}");
    assert!(first.chars().all(|c| c.is_ascii_hexdigit()), "{first}");
    assert_eq!(first, again);
    assert_ne!(first, edited);
    assert_ne!(first, retitled);
}

#[test]
fn the_title_and_the_body_are_not_run_together() {
    assert_ne!(
        hash_of("ticket-split-a", "A", "BC"),
        hash_of("ticket-split-b", "AB", "C")
    );
}
