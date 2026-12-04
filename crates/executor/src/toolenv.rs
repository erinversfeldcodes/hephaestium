//! What the tools a workspace runs need, which the agent's own environment does not hold: a
//! home for `mix`, `npm` and `npx` to keep their packages in, and the database of the run's
//! own to test against.
//!
//! The home is the workspace's own. What its setup fetches is first filled from the machine's
//! shared caches and published back to them after, so a package fetched once is not fetched
//! again. The database is made and dropped by the runtime that starts the executor,
//! on a server that holds nothing but runs' databases; the executor only passes it on.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use contracts::v1alpha1::Workload;
use heph::manifest::Manifest;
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
    if !workload.reads_only()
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

/// Whether the runtime gave this run a database.
#[must_use]
pub fn has_database(lookup: impl Fn(&str) -> Option<String>) -> bool {
    lookup(URL_VARIABLE).is_some_and(|url| !url.is_empty())
}

/// What the agent is told it can run in this workspace, and how, from the repository's own
/// manifest: the setup that has already run, and for each component the command that runs the
/// tests of only the files changed. A repository with no manifest to read is told only to run what
/// it changes. Whether the run has a database changes what a test can do, so the text says which.
#[must_use]
pub fn prompt_section(manifest: Option<&Manifest>, has_database: bool) -> String {
    let database = if has_database {
        "`DATABASE_URL` names a database of this run's own, on a server that holds only runs' databases; the runtime drops it when the run ends. Use it, and make no database of your own beside the ones the tests make for themselves."
    } else {
        "No database was given to this workspace, so a test that needs one cannot be run here: say so in the description, and leave it to CI."
    };
    let mut text = String::new();
    if let Some(manifest) = manifest {
        if !manifest.bootstrap.is_empty() {
            let steps: Vec<String> = manifest
                .bootstrap
                .iter()
                .map(|step| format!("`{}`", step.run.join(" ")))
                .collect();
            let _ = write!(
                text,
                "The repository's setup has already run in this workspace ({}), and its tools run in your environment. ",
                steps.join(", ")
            );
        }
        let commands: Vec<String> = manifest
            .components
            .iter()
            .filter_map(|(name, component)| {
                component.test_changed.as_ref().map(|words| {
                    format!(
                        "for the {name} component, run `{} <the paths of the changed test files>` from `{}`",
                        words.join(" "),
                        component.root
                    )
                })
            })
            .collect();
        if !commands.is_empty() {
            let _ = write!(
                text,
                "Run only the tests of what you change, and leave the whole suites to CI: {}. ",
                commands.join("; ")
            );
        }
    }
    if text.is_empty() {
        text.push_str("Run only the tests of what you change, and leave the whole suites to CI. ");
    }
    format!(
        "{text}{database} Quote the last lines of what you ran in the description, as the proof of it.\n\n"
    )
}

/// What the agent is told about migrations, where the repository has a gate that checks them: a
/// version is made by the repository's own generator and never written by hand, since agents
/// working at once who each pick a round number pick the same one, and a repeated version stops
/// the migrations from running.
#[must_use]
pub fn migrations_section(manifest: Option<&Manifest>) -> String {
    let Some(gate) = manifest.and_then(|manifest| manifest.gates.get("migrations")) else {
        return String::new();
    };
    format!(
        "If the change needs a database migration, make it with the repository's own generator, which stamps the version with the time to the second, and never write or edit a migration's version by hand: agents working at once who each pick a round number pick the same one, and a repeated version stops the migrations from running. The gate `migrations` (`{}`) checks it.\n\n",
        gate.run.join(" ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANOTHER_LAYOUT: &str = r#"schema_version = 0

[components.web]
root = "site"
paths = ["site/**"]
test_changed = ["sh", "run-one.sh"]

[[bootstrap]]
run = ["make", "deps"]
timeout_seconds = 60
"#;

    const THIS_REPOSITORY: &str = include_str!("../../../.athenaeum/manifest.toml");

    fn of(text: &str) -> Manifest {
        heph::manifest::parse(text).expect("a manifest")
    }

    #[test]
    fn a_repository_of_another_layout_is_told_nothing_about_this_one() {
        let text = prompt_section(Some(&of(ANOTHER_LAYOUT)), true);

        assert!(text.contains("sh run-one.sh"), "{text}");
        assert!(text.contains("`site`"), "{text}");
        assert!(text.contains("make deps"), "{text}");
        for ours in ["control-plane", "dashboard", "mix", "npm", "npx", "vitest"] {
            assert!(!text.contains(ours), "it names {ours}: {text}");
        }
    }

    #[test]
    fn this_repository_is_told_its_own_commands_from_its_manifest() {
        let text = prompt_section(Some(&of(THIS_REPOSITORY)), true);

        assert!(text.contains("scripts/test-changed.sh"), "{text}");
        assert!(text.contains("`control-plane`"), "{text}");
    }

    #[test]
    fn with_no_manifest_the_agent_is_told_only_to_run_what_it_changes() {
        let text = prompt_section(None, false);

        assert!(
            text.contains("Run only the tests of what you change"),
            "{text}"
        );
        assert!(text.contains("No database was given"), "{text}");
        for ours in ["control-plane", "mix", "npx"] {
            assert!(!text.contains(ours), "{text}");
        }
    }

    #[test]
    fn an_agent_with_a_database_is_told_to_use_it_and_make_no_other() {
        let with = prompt_section(None, true);

        assert!(with.contains("make no database of your own"), "{with}");
        assert!(with.contains("drops it when the run ends"), "{with}");
        assert!(prompt_section(None, false).contains("No database was given"));
    }

    #[test]
    fn migrations_are_spoken_of_only_where_a_gate_checks_them() {
        let with = migrations_section(Some(&of(THIS_REPOSITORY)));
        assert!(
            with.contains("never write or edit a migration's version by hand"),
            "{with}"
        );
        assert!(with.contains("scripts/check-migrations.sh"), "{with}");

        assert_eq!(migrations_section(Some(&of(ANOTHER_LAYOUT))), "");
        assert_eq!(migrations_section(None), "");
    }
}
