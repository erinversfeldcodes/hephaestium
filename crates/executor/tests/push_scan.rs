//! What is about to be pushed is read for a secret first: the change against its base, the commit
//! message, and the pull request's title and description. A secret the run holds, in its value or
//! in a listed change of it, and a well-known token's shape, stop the push: the run fails, says
//! which kind and where and never the secret, records the refusal, and pushes nothing.

mod common;

use std::fmt::Write as _;

use common::{Ran, finished, has_branch, manifest, rig, run_extra};
use contracts::v1alpha1::finished::Outcome;
use serde_json::{Value, json};

/// The model token the run holds, and each form of it an agent might write, made by `rev`,
/// `base64`, `xxd` and a URL encoder.
const HELD: &str = "an-oauth-token>for?the-model";
const FORMS: [(&str, &str); 9] = [
    ("exact", HELD),
    ("reversed", "ledom-eht?rof>nekot-htuao-na"),
    ("base64", "YW4tb2F1dGgtdG9rZW4+Zm9yP3RoZS1tb2RlbA=="),
    ("base64 unpadded", "YW4tb2F1dGgtdG9rZW4+Zm9yP3RoZS1tb2RlbA"),
    ("base64url", "YW4tb2F1dGgtdG9rZW4-Zm9yP3RoZS1tb2RlbA"),
    (
        "hex",
        "616e2d6f617574682d746f6b656e3e666f723f7468652d6d6f64656c",
    ),
    (
        "upper-case hex",
        "616E2D6F617574682D746F6B656E3E666F723F7468652D6D6F64656C",
    ),
    ("percent-encoded", "an-oauth-token%3Efor%3Fthe-model"),
    (
        "percent-encoded in full",
        "%61%6e%2d%6f%61%75%74%68%2d%74%6f%6b%65%6e%3e%66%6f%72%3f%74%68%65%2d%6d%6f%64%65%6c",
    ),
];

/// The shapes of well-known tokens, made of pieces here so that this file holds none whole.
fn shapes() -> [(&'static str, String); 6] {
    [
        ("a GitHub token", format!("gh{}_{}", 'p', "a1".repeat(18))),
        (
            "a GitHub token",
            format!("github_{}_{}", "pat", "Z9_".repeat(8)),
        ),
        (
            "an Anthropic key",
            format!("sk-ant-{}", "api03-Ab_9".repeat(3)),
        ),
        (
            "an AWS access key id",
            format!("AK{}{}", "IA", "ABCDEFGH12345678"),
        ),
        (
            "a private key",
            format!("-----BEGIN RSA {} KEY-----", "PRIVATE"),
        ),
        (
            "a private key",
            format!("-----BEGIN {} KEY-----", "PRIVATE"),
        ),
    ]
}

const SUBJECT: &str = "fix: make the greeting friendlier";

/// Where the text is put by the agent.
#[derive(Clone, Copy, Debug)]
enum Place {
    /// A line of a file of the change.
    Change,
    /// The body of the commit message.
    Message,
    /// The description the agent writes for the pull request.
    Description,
}

impl Place {
    fn script(self, text: &str) -> String {
        let (file, message, description) = match self {
            Self::Change => (text, "", ""),
            Self::Message => ("", text, ""),
            Self::Description => ("", "", text),
        };
        let mut script = format!(
            "mkdir -p web; echo changed > web/changed.txt; printf '%s\\n' 'first' '{file}' > web/leak.txt; printf '%s\\n\\n%s\\n' '{SUBJECT}' '{message}' > .heph-commit-message;"
        );
        if !description.is_empty() {
            let _ = write!(
                script,
                " printf '%s\\n' '{description}' > .heph-description.md;"
            );
        }
        let _ = write!(
            script,
            " echo '{}'",
            json!({"agentMessage": {"text": "done"}})
        );
        script
    }

    /// What a refusal says of where.
    fn said(self) -> &'static str {
        match self {
            Self::Change => "web/leak.txt line 2",
            Self::Message => "commit message",
            Self::Description => "pull request description",
        }
    }
}

/// Run the agent's script to the push, and say where the repository it would push to is.
fn delivering(name: &str, script: &str) -> (Ran, std::path::PathBuf) {
    let rig = rig(name, &manifest(&[]));
    let source = rig.source.clone();
    let ran = run_extra(rig, script, true, &[], &[("CLAUDE_CODE_OAUTH_TOKEN", HELD)]);
    (ran, source)
}

fn gh_was_called(ran: &Ran) -> bool {
    ran.scratch.path("seen/gh-args.txt").exists()
}

/// Everything the run said and kept, whole.
fn everything(ran: &Ran) -> String {
    format!(
        "{}\n{}\n{}",
        ran.stderr(),
        String::from_utf8_lossy(&ran.output.stdout),
        std::fs::read_to_string(ran.scratch.path("record.json")).unwrap_or_default()
    )
}

/// The run was refused at the push for this kind in this place, and nothing was pushed.
fn assert_refused(ran: &Ran, source: &std::path::Path, kind: &str, place: &str, secret: &str) {
    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    let events = ran.events();
    let (outcome, reason) = finished(&events);
    assert_eq!(outcome, Outcome::Failed, "{reason}");
    assert!(reason.contains("nothing was pushed"), "{reason}");
    assert!(reason.contains(kind), "{kind} not in {reason}");
    assert!(reason.contains(place), "{place} not in {reason}");
    assert!(!has_branch(source), "a branch was pushed");
    assert!(!gh_was_called(ran), "a pull request was asked for");
    assert!(
        !everything(ran).contains(secret),
        "the secret is in what the run said or kept"
    );
    let refused = ran.record().refused;
    assert!(
        refused
            .iter()
            .any(|r| r.layer == "output" && r.why.contains(kind) && !r.what.contains(secret)),
        "{refused:?}"
    );
    assert!(
        events
            .iter()
            .all(|event| !format!("{event:?}").contains("PullRequestOpened")),
        "a pull request was opened"
    );
}

fn refused_in(place: Place) {
    // A held secret, in its value and in each of its forms.
    for (form, text) in FORMS {
        let (ran, source) = delivering(
            &format!("push-{place:?}-{}", form.replace(' ', "-")),
            &place.script(text),
        );
        let kind = if form == "exact" {
            "the value of the secret CLAUDE_CODE_OAUTH_TOKEN".to_owned()
        } else {
            let shown = form.replace(" unpadded", "");
            format!("the value of the secret CLAUDE_CODE_OAUTH_TOKEN ({shown})")
        };
        assert_refused(&ran, &source, &kind, place.said(), text);
    }
    // A shape of a well-known token, which nothing here holds.
    for (kind, text) in shapes() {
        let (ran, source) = delivering(&format!("push-{place:?}-shape"), &place.script(&text));
        assert_refused(&ran, &source, kind, place.said(), &text);
    }
}

#[test]
fn a_secret_or_a_token_shape_in_the_change_stops_the_push() {
    refused_in(Place::Change);
}

#[test]
fn a_secret_or_a_token_shape_in_the_commit_message_stops_the_push() {
    refused_in(Place::Message);
}

#[test]
fn a_secret_or_a_token_shape_in_the_pull_requests_description_stops_the_push() {
    refused_in(Place::Description);
}

#[test]
fn the_workspace_of_a_run_that_was_refused_is_kept_as_for_any_failed_delivery() {
    let (ran, _source) = delivering("push-kept", &Place::Change.script(FORMS[0].1));

    let events: Vec<Value> = String::from_utf8_lossy(&ran.output.stdout)
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    let workspace = events
        .iter()
        .find_map(|event| event["workspaceReady"]["path"].as_str())
        .expect("a workspace");
    assert!(
        std::path::Path::new(workspace)
            .join("web/leak.txt")
            .exists(),
        "the workspace was removed"
    );
}

#[test]
fn a_clean_change_with_near_misses_is_delivered_as_before() {
    // Text that is close to each shape and is none of them, and a part of the secret.
    let (ran, source) = delivering(
        "push-clean",
        &Place::Change.script(
            "ghp_short sk-ant-x AKIAlowercase0000000000 -----BEGIN CERTIFICATE----- an-oauth-token",
        ),
    );

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    let (outcome, reason) = finished(&ran.events());
    assert_eq!(outcome, Outcome::Completed, "{reason}");
    assert!(has_branch(&source));
    assert!(gh_was_called(&ran));
}

/// A script whose commit subject is `subject` and whose change holds each of `file_lines`.
fn script_with(subject: &str, file_lines: &[&str]) -> String {
    let mut script =
        String::from("mkdir -p web; echo changed > web/changed.txt; : > web/leak.txt;");
    for line in file_lines {
        let _ = write!(script, " printf '%s\\n' '{line}' >> web/leak.txt;");
    }
    let _ = write!(
        script,
        " printf '%s\\n' '{subject}' > .heph-commit-message; echo '{}'",
        json!({"agentMessage": {"text": "done"}})
    );
    script
}

#[test]
fn a_secret_in_the_commit_subject_alone_stops_the_push() {
    // The subject is the pull request's title, which people read first and which is read
    // apart from the body.
    let subject = format!("fix: {HELD}");
    let rig = rig("push-subject", &manifest(&[]));
    let source = rig.source.clone();
    let ran = run_extra(
        rig,
        &script_with(&subject, &["a clean line"]),
        true,
        &[],
        &[("CLAUDE_CODE_OAUTH_TOKEN", HELD)],
    );

    let (outcome, reason) = finished(&ran.events());
    assert_eq!(outcome, Outcome::Failed, "{reason}");
    assert!(reason.contains("nothing was pushed"), "{reason}");
    assert!(
        reason.contains("commit message") || reason.contains("pull request title"),
        "{reason}"
    );
    assert!(!has_branch(&source));
    assert!(!everything(&ran).contains(HELD));
}

#[test]
fn a_secret_of_exactly_eight_characters_is_held_and_one_of_seven_is_not() {
    for (secret, refused) in [("abcd-123", true), ("abcd-12", false)] {
        let rig = rig(&format!("push-len-{}", secret.len()), &manifest(&[]));
        let source = rig.source.clone();
        let ran = run_extra(
            rig,
            &script_with("fix: a change", &["a line", secret]),
            true,
            &[],
            &[("CLAUDE_CODE_OAUTH_TOKEN", secret)],
        );

        let (outcome, reason) = finished(&ran.events());
        if refused {
            assert_eq!(outcome, Outcome::Failed, "{secret}: {reason}");
            assert!(reason.contains("nothing was pushed"), "{reason}");
            assert!(!has_branch(&source));
        } else {
            assert_eq!(outcome, Outcome::Completed, "{secret}: {reason}");
            assert!(has_branch(&source));
        }
    }
}

#[test]
fn a_secret_split_over_two_lines_is_not_read_and_the_guardrails_say_so() {
    // Only a line is read as a line: a value broken by a newline is two pieces, neither of which
    // is the value. `docs/guardrails.md` lists this among what the push scan does not read.
    let (first, second) = HELD.split_at(HELD.len() / 2);
    let rig = rig("push-split", &manifest(&[]));
    let source = rig.source.clone();
    let ran = run_extra(
        rig,
        &script_with("fix: a change", &[first, second]),
        true,
        &[],
        &[("CLAUDE_CODE_OAUTH_TOKEN", HELD)],
    );

    let (outcome, reason) = finished(&ran.events());
    assert_eq!(outcome, Outcome::Completed, "{reason}");
    assert!(has_branch(&source));
    let guardrails = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/guardrails.md"),
    )
    .expect("the guardrails");
    assert!(
        guardrails.contains("split"),
        "the guardrails no longer say that a split value is not read"
    );
}

/// A change of about seven megabytes in two files, whose first line is, or whose last line is,
/// the secret. A file may not be more than five.
fn big_change(secret_first: bool) -> String {
    let (first, last) = if secret_first {
        (HELD, "the end")
    } else {
        ("the start", HELD)
    };
    let pad = "awk 'BEGIN { for (i = 0; i < 150000; i++) print \"padding padding padding\" }'";
    format!(
        "mkdir -p web; printf '%s\\n' '{first}' > web/big1.txt; {pad} >> web/big1.txt; {pad} > web/big2.txt; printf '%s\\n' '{last}' >> web/big2.txt; printf '{SUBJECT}\\n' > .heph-commit-message; echo '{}'",
        json!({"agentMessage": {"text": "done"}})
    )
}

#[test]
fn a_change_larger_than_the_limit_is_read_as_far_as_the_limit_and_the_run_says_so() {
    let limit = executor::scan::DIFF_LIMIT.to_string();

    // A secret inside the first bytes is found, and the refusal says how much was read.
    let (ran, _source) = delivering("push-big-first", &big_change(true));
    let (outcome, reason) = finished(&ran.events());
    assert_eq!(outcome, Outcome::Failed, "{reason}");
    assert!(reason.contains("web/big1.txt line 1"), "{reason}");
    assert!(reason.contains(&format!("first {limit} bytes")), "{reason}");

    // One after them is not, and the log says that only that much was read.
    let (ran, source) = delivering("push-big-last", &big_change(false));
    let (outcome, reason) = finished(&ran.events());
    assert_eq!(outcome, Outcome::Completed, "{reason}");
    assert!(has_branch(&source));
    assert!(
        ran.stderr().contains(&format!("first {limit} bytes")),
        "{}",
        ran.stderr()
    );
}
