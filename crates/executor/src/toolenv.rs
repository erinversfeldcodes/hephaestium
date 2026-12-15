//! What the tools a workspace runs need, which the agent's own environment does not hold: a
//! home for `mix`, `npm` and `npx` to keep their packages in, and the database of the run's
//! own to test against.
//!
//! The home is the workspace's own. What its setup fetches is first filled from the machine's
//! shared caches and published back to them after, so a package fetched once is not fetched
//! again. The database of a run that is not contained is made and dropped by the runtime that
//! starts the executor, on a server that holds nothing but runs' databases; the executor only
//! passes it on. That one is an address on the host, which a container cannot reach, so a contained
//! run is given the database started for it in a container of its own (`heph::container_database`),
//! and never the host's.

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
    workspace
        .parent()
        .unwrap_or(workspace)
        .join(heph::container::TOOL_HOME)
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
        && let Some(url) = given(lookup)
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

/// The address of the database this run's commands are given, where they have one.
///
/// A contained run's commands cannot reach an address on the host, where the runtime's database
/// is, so what a contained run is given is the database started for it in a container of its own,
/// and never the host's. An uncontained run is given the one the runtime made.
fn given(lookup: impl Fn(&str) -> Option<String>) -> Option<String> {
    if heph::container::active() {
        return heph::container_database::url();
    }
    lookup(URL_VARIABLE).filter(|url| !url.is_empty())
}

/// What a variable a gate or a stack declares it needs is, where the run's database is it: the
/// address of the database of a contained run, which no variable of the executor's environment
/// holds. Nothing for any other name, and nothing for `DATABASE_URL` where the run has none, so
/// that a contained gate is never handed an address it cannot reach.
#[must_use]
pub fn declared(name: &str, lookup: impl Fn(&str) -> Option<String>) -> Option<Option<String>> {
    (name == DATABASE_URL && heph::container::active()).then(|| given(lookup))
}

/// Whether the runtime gave this run a database.
#[must_use]
pub fn has_database(lookup: impl Fn(&str) -> Option<String>) -> bool {
    given(lookup).is_some()
}

/// Whether the repository's manifest declares that a gate or its stack needs `DATABASE_URL`: the
/// one place a repository says it needs a database, and so the only reason to start one for a
/// contained run.
#[must_use]
pub fn needs_database(manifest: &Manifest) -> bool {
    manifest
        .gates
        .values()
        .any(|gate| gate.requires.contains_key(DATABASE_URL))
        || manifest
            .stack
            .as_ref()
            .is_some_and(|stack| stack.requires.contains_key(DATABASE_URL))
}

/// What the agent is told it can run in this workspace, from the repository's own manifest: the
/// setup that has already run. Whether the run has a database changes what a test can do, so the
/// text says which. What it is told of running tests, and the command of each component that
/// runs the tests of only the files changed, is said once, by the prompt's testing section, and
/// not here.
#[must_use]
pub fn prompt_section(manifest: Option<&Manifest>, has_database: bool) -> String {
    let contained = heph::container::active();
    let database = match (has_database, contained) {
        (true, true) => "`DATABASE_URL` names a PostgreSQL database of this run's own, on a server that was started for the run in a container beside yours, from this repository's own image; only this run's containers can reach it, its data is in memory, and it is dropped with the run (also if the run is killed). Use it, and make no database of your own beside the ones the tests make for themselves; start no PostgreSQL server of your own.".to_owned(),
        (true, false) => "`DATABASE_URL` names a database of this run's own, on a server that holds only runs' databases; the runtime drops it when the run ends. Use it, and make no database of your own beside the ones the tests make for themselves.".to_owned(),
        (false, true) => match heph::container_database::absence() {
            Some(why) => format!(
                "No database was given to this workspace ({why}), so a test that needs one cannot be run here: say so in the description, and leave it to CI."
            ),
            None => "No database was given to this workspace, so a test that needs one cannot be run here: say so in the description, and leave it to CI.".to_owned(),
        },
        (false, false) => "No database was given to this workspace, so a test that needs one cannot be run here: say so in the description, and leave it to CI.".to_owned(),
    };
    let mut text = String::new();
    if let Some(manifest) = manifest
        && !manifest.bootstrap.is_empty()
    {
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

    #[test]
    fn the_home_of_a_workspace_is_the_one_a_container_gives_a_command_that_names_none() {
        // The mount is the work directory, which holds every workspace.
        assert_eq!(
            home(Path::new("/work/run-1")),
            Path::new("/work").join(heph::container::TOOL_HOME)
        );
    }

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

        assert!(text.contains("make deps"), "{text}");
        for ours in ["control-plane", "dashboard", "mix", "npm", "npx", "vitest"] {
            assert!(!text.contains(ours), "it names {ours}: {text}");
        }
    }

    #[test]
    fn this_repository_is_told_its_own_setup_from_its_manifest() {
        let text = prompt_section(Some(&of(THIS_REPOSITORY)), true);

        assert!(text.contains("mix deps.get"), "{text}");
        assert!(text.contains("npm ci"), "{text}");
    }

    #[test]
    fn with_no_manifest_the_agent_is_told_only_about_its_database() {
        let text = prompt_section(None, false);

        assert!(!text.contains("setup"), "{text}");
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
