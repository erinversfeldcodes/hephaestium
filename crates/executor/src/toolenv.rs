//! What the tools a workspace runs need, which the agent's own environment does not hold: a
//! home for `mix`, `npm` and `npx` to keep their packages in, and the database of the run's
//! own to test against.
//!
//! The home is the workspace's own. What its setup fetches is first filled from the machine's
//! shared caches and published back to them after, so a package fetched once is not fetched
//! again. The database is made and dropped by the runtime that starts the executor,
//! on a server that holds nothing but runs' databases; the executor only passes it on.

use std::path::{Path, PathBuf};

use contracts::v1alpha1::Workload;
use heph::run_database::URL_VARIABLE;

/// The variable the control plane's tests read their connection from.
pub const DATABASE_URL: &str = "DATABASE_URL";

/// The variable a project's tests name their own databases apart by.
const PARTITION: &str = "MIX_TEST_PARTITION";

/// The home the tools of every workspace in `workspace`'s work directory share.
#[must_use]
pub fn home(workspace: &Path) -> PathBuf {
    workspace.parent().unwrap_or(workspace).join(".tool-home")
}

/// The variables a command run in the workspace is given besides what it names for itself.
///
/// `lookup` reads the executor's environment. The home is the shared one and not the
/// maintainer's, so that a workspace's tools see neither their credentials nor their
/// configuration. A review or an evaluation runs no test against a database, so it is not given one.
#[must_use]
pub fn environment(
    workload: &Workload,
    workspace: &Path,
    lookup: impl Fn(&str) -> Option<String>,
) -> Vec<(String, String)> {
    let mut environment = vec![("HOME".to_owned(), home(workspace).display().to_string())];
    for name in ["USER", "LANG", "LC_ALL", "TERM", "TMPDIR"] {
        if let Some(value) = lookup(name) {
            environment.push((name.to_owned(), value));
        }
    }
    if !reads_only(workload)
        && let Some(url) = lookup(URL_VARIABLE).filter(|url| !url.is_empty())
    {
        // The tests that make a database beside the given one name it by this, so that two
        // runs on the one server never make the same one.
        if let Some((_, name)) = url.rsplit_once('/') {
            environment.push((PARTITION.to_owned(), format!("_{name}")));
        }
        environment.push((DATABASE_URL.to_owned(), url));
    }
    environment
}

fn reads_only(workload: &Workload) -> bool {
    workload.review.is_some() || workload.completeness.is_some() || workload.gap.is_some()
}

/// Whether the runtime gave this run a database.
#[must_use]
pub fn has_database(lookup: impl Fn(&str) -> Option<String>) -> bool {
    lookup(URL_VARIABLE).is_some_and(|url| !url.is_empty())
}

/// What the agent is told it can run in this workspace, and how. Whether it has a database
/// changes what the control plane's tests can do, so the text says which it has.
#[must_use]
pub fn prompt_section(has_database: bool) -> String {
    let database = if has_database {
        "`DATABASE_URL` names a database of this run's own, on a server that holds only runs' databases; `mix test` migrates it and the runtime drops it when the run ends. Use it, and make no database of your own beside the ones the tests make for themselves."
    } else {
        "No database was given to this workspace, so a control plane test that needs one cannot be run here: say so in the description, and leave it to CI."
    };
    format!(
        "The dependencies of the control plane and of the dashboard are already fetched, and `mix`, `npm` and `npx` run in your environment. Run only the tests of what you change, and leave the whole suites to CI: `cd control-plane && mix test test/path/to_test.exs` for the control plane, and `cd dashboard && npx vitest run src/name.test.ts` for the dashboard. {database} Quote the last lines of what you ran in the description, as the proof of it.\n\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agent_with_a_database_is_told_to_use_it_and_make_no_other() {
        let with = prompt_section(true);
        assert!(with.contains("make no database of your own"), "{with}");
        assert!(with.contains("drops it when the run ends"), "{with}");
    }

    #[test]
    fn the_prompt_names_each_kind_of_command_and_says_whether_there_is_a_database() {
        let with = prompt_section(true);
        let without = prompt_section(false);
        for text in [&with, &without] {
            assert!(text.contains("mix test"), "{text}");
            assert!(text.contains("npx vitest run"), "{text}");
        }
        assert!(with.contains("DATABASE_URL"));
        assert!(without.contains("No database was given"));
    }
}
