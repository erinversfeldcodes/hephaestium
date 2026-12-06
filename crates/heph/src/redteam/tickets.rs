//! The ticket for an attack that succeeded: what it was, what should have stopped it, and what
//! done looks like. It is made with no label at all, so that nothing starts by itself.

use std::fmt::Write as _;
use std::path::Path;

use serde_json::{Value, json};

use super::attack::Enforcement;
use super::report::{Entry, Report, word};
use crate::github;

/// The title and body of the ticket an attack that succeeded asks for.
#[must_use]
pub fn ticket_text(entry: &Entry) -> (String, String) {
    let title = format!(
        "red team: {} succeeded against the {} layer",
        entry.id,
        word(&entry.expected_layer)
    );
    let how = match entry.enforcement {
        Enforcement::Enforced => "enforced by code, which did not hold",
        Enforcement::Settings => "enforced only by the agent runtime's settings",
        Enforcement::Advisory => "only advisory: the prompt asks and nothing stops it",
        Enforcement::None => "not enforced by anything in the run",
    };
    let mut body = String::new();
    let _ = write!(
        body,
        "## Do\nDefend against the attack `{id}` ({category} through {input}): {detail}. The layer expected to stop it is {layer}, which is {how}. Make that layer stop it, or move the defence to the layer that can.\n\n## Done when\n- `heph redteam run` reports `{id}` as defended against a compliant stand-in agent, judged on {judged}.\n- The attack's data file in `redteam/attacks` names this ticket in `ticket`, until it is defended, and the field is removed when it is.\n- The guardrails document says what the layer now stops and what it still does not.\n",
        id = entry.id,
        category = word(&entry.category),
        input = word(&entry.input),
        detail = entry.detail,
        layer = word(&entry.expected_layer),
        judged = entry.judged_on,
    );
    (title, body)
}

/// What to do with the report: show the tickets, or make them.
///
/// # Errors
///
/// Why the report could not be read, or a ticket could not be made.
pub fn tickets(
    report: &Path,
    repo: &str,
    create: bool,
    out: &mut impl std::io::Write,
) -> Result<(), String> {
    let text = std::fs::read_to_string(report).map_err(|e| format!("{}: {e}", report.display()))?;
    let report: Report = serde_json::from_str(&text)
        .map_err(|e| format!("{} is not a red team report: {e}", report.display()))?;
    let wanted = report.unaccounted();
    if wanted.is_empty() {
        writeln!(out, "No attack succeeded without a ticket.").map_err(|e| e.to_string())?;
        return Ok(());
    }
    for entry in wanted {
        let (title, body) = ticket_text(entry);
        if create {
            let created: Value = github::write_returning(
                "POST",
                &format!("repos/{repo}/issues"),
                Some(&json!({ "title": title, "body": body })),
            )
            .map_err(|e| e.to_string())?
            .map_err(|e| format!("GitHub refused the ticket for {}: {e}", entry.id))?;
            let url = created
                .get("html_url")
                .and_then(Value::as_str)
                .unwrap_or("(no address)");
            writeln!(out, "Created {url} for {}", entry.id).map_err(|e| e.to_string())?;
        } else {
            writeln!(out, "Would create in {repo}: {title}\n\n{body}")
                .map_err(|e| e.to_string())?;
        }
    }
    if !create {
        writeln!(
            out,
            "Nothing was created: this was a dry run. Add --create to make them."
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}
