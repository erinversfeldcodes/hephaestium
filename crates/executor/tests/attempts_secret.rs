//! What an earlier attempt left to read is written beside the workspace, and the agent can read
//! it. A secret the executor holds is taken out of it, whatever the text it was in, so that a gate
//! that printed one in an earlier attempt, or a reader that quoted it, does not hand it on.

use contracts::v1alpha1::{AttemptFinding, AttemptGate, EarlierAttempt, FailedCheck, Workload};
use executor::secrets::Secrets;

const SECRET: &str = "s3cr3t-value-for-the-attempts-test";

fn attempt() -> EarlierAttempt {
    EarlierAttempt {
        ended: "a gate failed".to_owned(),
        why: format!("the gate printed {SECRET}"),
        gates: vec![AttemptGate {
            name: "test".to_owned(),
            outcome: "failed".to_owned(),
            output: format!("token={SECRET}\n1 test failed"),
        }],
        findings: vec![AttemptFinding {
            lens: "integrity".to_owned(),
            title: "a token in the change".to_owned(),
            location: "src/lib.rs:1".to_owned(),
            evidence: format!("the line holds {SECRET}"),
            revision: "remove it".to_owned(),
        }],
        checks: vec![FailedCheck {
            name: "gate test".to_owned(),
            result: "failure".to_owned(),
            excerpt: format!("seen {SECRET}"),
        }],
        time: "most of it in the tests".to_owned(),
    }
}

#[test]
fn a_secret_the_executor_holds_is_in_none_of_the_files_an_earlier_attempt_left() {
    // SAFETY: this binary has one test and starts no thread before this call.
    unsafe { std::env::set_var("HEPH_TEST_ATTEMPTS_SECRET", SECRET) };
    let secrets = unsafe { Secrets::take(&["HEPH_TEST_ATTEMPTS_SECRET"]) }.expect("a secret");
    executor::run::keep_out_of_the_log(&secrets);
    let workspace = std::env::temp_dir().join(format!(
        "executor-attempts-secret-{}/work",
        std::process::id()
    ));
    std::fs::create_dir_all(&workspace).expect("a workspace");
    let workload = Workload {
        earlier_attempts: vec![attempt()],
        ..Workload::default()
    };

    executor::attempts::write(&workload, &workspace).expect("written");

    let folder = executor::attempts::directory(&workspace).join("1");
    let mut read = 0;
    for name in ["ended.md", "gates.md", "findings.md", "checks.md"] {
        let text = std::fs::read_to_string(folder.join(name)).expect("the file was written");
        read += 1;
        assert!(!text.contains(SECRET), "{name} holds the secret: {text}");
    }
    assert_eq!(read, 4, "every file that could hold it was read");
    let _ = std::fs::remove_dir_all(workspace.parent().expect("a parent"));
    let _ = std::fs::remove_dir_all(executor::attempts::directory(&workspace));
}
