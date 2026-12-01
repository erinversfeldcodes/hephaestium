//! The account a revision gives of each blocking finding it was started by: what it changed
//! and what shows it, or why the finding cannot be met. The agent leaves it in a file; the
//! runtime pushes nothing until every finding has one.

use std::fs;
use std::path::Path;

use contracts::v1alpha1::{FailedCheck, FindingAccount, Workload};
use serde_json::Value;

/// Where the agent leaves the accounts, at the workspace root: a JSON array.
pub const FILE: &str = ".heph-findings.json";

/// The names of the blocking review findings a revision was started by. A failed check is
/// not one: what shows it is met is the check passing.
#[must_use]
pub fn expected(workload: &Workload) -> Vec<String> {
    workload
        .revision
        .as_ref()
        .map_or_else(Vec::new, |revision| of(&revision.failures))
}

/// The names among `failures` that are blocking review findings.
#[must_use]
pub fn of(failures: &[FailedCheck]) -> Vec<String> {
    failures
        .iter()
        .filter(|failure| failure.result == "needs_revision" && failure.name.contains(" review: "))
        .map(|failure| failure.name.clone())
        .collect()
}

/// The accounts the agent left of `expected`, in that order.
///
/// # Errors
///
/// Returns the findings that have none: no entry, or one that says neither what changed and
/// what shows it, nor why it cannot be met.
pub fn read(workspace: &Path, expected: &[String]) -> Result<Vec<FindingAccount>, Vec<String>> {
    let written: Vec<Value> = fs::read_to_string(workspace.join(FILE))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    let text = |entry: &Value, key: &str| entry[key].as_str().unwrap_or_default().trim().to_owned();
    let mut accounts = Vec::new();
    let mut missing = Vec::new();
    for finding in expected {
        let account = written
            .iter()
            .find(|entry| text(entry, "finding") == *finding)
            .map(|entry| FindingAccount {
                finding: finding.clone(),
                changed: text(entry, "changed"),
                evidence: text(entry, "evidence"),
                cannot: text(entry, "cannot"),
            })
            .filter(|a| !a.cannot.is_empty() || (!a.changed.is_empty() && !a.evidence.is_empty()));
        match account {
            Some(account) => accounts.push(account),
            None => missing.push(finding.clone()),
        }
    }
    if missing.is_empty() {
        Ok(accounts)
    } else {
        Err(missing)
    }
}

/// What the agent is told to write, for a revision that has findings to account for.
#[must_use]
pub fn instruction(file: &str, expected: &[String]) -> String {
    let names: Vec<String> = expected
        .iter()
        .map(|name| format!("- {}", Value::String(name.clone())))
        .collect();
    format!(
        "Before you finish, write a JSON array to `{file}` with one object for each of these findings, its `finding` being the name exactly as given:\n{}\nEach object says either what you did, as `changed` (what you changed) and `evidence` (the test, command and output, or file and line that shows it), or, only where the finding cannot be met, `cannot` (why not, in words a person can act on). Nothing is pushed while a finding has no account. A finding you say cannot be met is put to a person with your reason; it is not dropped.\n\n",
        names.join("\n")
    )
}

/// What a person is asked when findings cannot be met, or nothing when all can.
#[must_use]
pub fn question(accounts: &[FindingAccount]) -> Option<String> {
    let unmet: Vec<String> = accounts
        .iter()
        .filter(|account| !account.cannot.is_empty())
        .map(|account| format!("- {}: {}", account.finding, account.cannot))
        .collect();
    (!unmet.is_empty()).then(|| {
        format!(
            "The revision says these review findings cannot be met. What should be done about them?\n{}",
            unmet.join("\n")
        )
    })
}
