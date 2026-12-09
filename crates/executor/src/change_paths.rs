//! Holding a change to the paths its ticket may change, before anything is pushed.
//!
//! The list is the workload's: read from the ticket's text once, when the workload was made, and
//! carried in the workload. Nothing here reads the ticket's text, the workspace or anything the
//! agent can write for the list, so the agent cannot widen it.

use std::fmt::Write as _;
use std::path::Path;

use contracts::change_paths;
use contracts::v1alpha1::Workload;

/// The most files a refusal names. The rest are counted.
const MOST_NAMED: usize = 10;

/// The list the workload carries, or none when its ticket names none.
fn list(workload: &Workload) -> &[String] {
    workload
        .ticket
        .as_ref()
        .map_or(&[][..], |ticket| ticket.change_paths.as_slice())
}

/// The files of the change, from the commit it is measured from to the head, that the list does
/// not match. Added, changed and deleted files are all counted, and a renamed file is counted as
/// the deleted old name and the added new one, so a file moved out of the list is found by where
/// it went and one moved in by where it came from. Nothing is outside the list of a ticket that
/// has none.
///
/// # Errors
///
/// That the change could not be read. A change that could not be read is not one that was
/// checked.
pub fn outside(workload: &Workload, workspace: &Path, since: &str) -> Result<Vec<String>, String> {
    let patterns = list(workload);
    if patterns.is_empty() {
        return Ok(Vec::new());
    }
    let touched = crate::git::touched_files(workspace, since)?;
    let touched: Vec<&str> = touched.iter().map(String::as_str).collect();
    Ok(change_paths::outside(patterns, &touched)
        .into_iter()
        .map(str::to_owned)
        .collect())
}

/// What the agent is told of the list, so that it stays inside it and says so when the ticket
/// cannot be done inside it. Nothing for a ticket that names none.
#[must_use]
pub fn section(list: &[String]) -> String {
    if list.is_empty() {
        return String::new();
    }
    let allowed: Vec<String> = list.iter().map(|pattern| format!("`{pattern}`")).collect();
    format!(
        "You may change only these paths, which the ticket names: {}. A file that none of them matches, whether you add, change, delete or rename it (a renamed file counts under both its names), stops the run before anything is pushed. If the ticket cannot be done inside them, make no change outside them and write one question to the question file saying which path you need and why.\n\n",
        allowed.join(", ")
    )
}

/// How a refusal names the files: the first few, and how many more.
fn named(files: &[String]) -> String {
    let shown: Vec<String> = files
        .iter()
        .take(MOST_NAMED)
        .map(|file| format!("`{file}`"))
        .collect();
    let mut text = shown.join(", ");
    if files.len() > MOST_NAMED {
        let _ = write!(text, " and {} more", files.len() - MOST_NAMED);
    }
    text
}

/// Why nothing was pushed, for the refusal on the record and the end of the run.
#[must_use]
pub fn reason(files: &[String]) -> String {
    format!(
        "nothing was pushed: the change touches {} outside the paths the ticket may change",
        named(files)
    )
}

/// What a person is asked when a change reached outside the list.
#[must_use]
pub fn question(files: &[String], list: &[String]) -> String {
    let allowed: Vec<String> = list.iter().map(|pattern| format!("`{pattern}`")).collect();
    format!(
        "The change touches {} outside the paths this ticket may change ({}), so nothing was pushed. Either widen the list under \"{}\" in the ticket to cover them and approve the ticket again, or answer that you want a smaller change that stays inside the list.",
        named(files),
        allowed.join(", "),
        change_paths::HEADING
    )
}

/// What a person is asked when the ticket's list could not be used.
#[must_use]
pub fn problem_question(problem: &str) -> String {
    format!(
        "The list of paths this ticket may change cannot be used, so no agent was run: {problem}. Put the list under \"{}\" right in the ticket, as bullets that name paths relative to the repository (`src/auth/**`, `README.md`), or take the heading out to leave the ticket unlimited, and approve the ticket again.",
        change_paths::HEADING
    )
}

/// The refusal for a workload whose change is outside its list: why, and what to ask. None when
/// the change is inside it, the ticket has no list, or the change touched nothing.
///
/// # Errors
///
/// The reason, when the change could not be read.
pub fn refusal(
    workload: &Workload,
    workspace: &Path,
    since: &str,
) -> Result<Option<(String, String)>, String> {
    let files = outside(workload, workspace, since)?;
    if files.is_empty() {
        return Ok(None);
    }
    Ok(Some((reason(&files), question(&files, list(workload)))))
}
