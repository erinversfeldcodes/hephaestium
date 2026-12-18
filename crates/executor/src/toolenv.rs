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

/// What the run gives the agent, as the executor knows it when it builds the prompt: facts of the
/// run and never text of the repository, and never a value of a variable.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Provides {
    /// Whether the run has a database of its own.
    pub database: bool,
    /// Whether the run's network is limited; nothing where the run is not contained.
    pub limited_network: Option<bool>,
    /// The gates that would be left to their check for want of what the run lacks, each with the
    /// names of what it lacks.
    pub deferred: Vec<(String, Vec<String>)>,
    /// The tools of a short fixed list and whether the image has each; nothing where the image
    /// was not asked.
    pub tools: Option<Vec<(String, bool)>>,
}

/// The paragraph that says what the run provides. Empty when there is nothing to say.
#[must_use]
pub fn provides_section(provides: &Provides) -> String {
    let mut facts: Vec<String> = Vec::new();
    if provides.database {
        facts.push(format!(
            "`{DATABASE_URL}` holds the address of a database of this run's own, and you may build and start the repository's own server against it"
        ));
    }
    match provides.limited_network {
        Some(true) => facts
            .push("the network is limited to a list of hosts, and others are refused".to_owned()),
        Some(false) => facts.push("the network is open".to_owned()),
        None => {}
    }
    if !provides.deferred.is_empty() {
        let gates: Vec<String> = provides
            .deferred
            .iter()
            .map(|(name, lacks)| format!("`{name}` (needs {})", lacks.join(", ")))
            .collect();
        facts.push(format!(
            "these gates are left to their check on the pull request for want of what this run lacks, so do not wait for them and do not call them owed: {}",
            gates.join(", ")
        ));
    }
    if let Some(tools) = &provides.tools {
        let named = |present: bool| -> String {
            tools
                .iter()
                .filter(|(_, has)| *has == present)
                .map(|(name, _)| name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        };
        let (has, lacks) = (named(true), named(false));
        let mut said = String::from("the image");
        if !has.is_empty() {
            let _ = write!(said, " has {has}");
        }
        if !lacks.is_empty() {
            let _ = write!(
                said,
                "{} lacks {lacks}",
                if has.is_empty() { "" } else { " and" }
            );
        }
        facts.push(said);
    }
    if facts.is_empty() {
        return String::new();
    }
    format!("What this run provides: {}.\n\n", facts.join("; "))
}

/// The tools the image is asked about, which a task usually reaches for.
const TOOLS: [&str; 7] = [
    "node",
    "npm",
    "psql",
    "just",
    "cargo-nextest",
    "curl",
    "git",
];

/// What the image was found to have, from the one question asked at the start of the run.
static FOUND: std::sync::Mutex<Option<Vec<(String, bool)>>> = std::sync::Mutex::new(None);

/// The question put to the image, which prints a line for each tool of the list: its name behind
/// `+` when the image has it and behind `-` when it does not. The marker is how a test's
/// stand-in knows it.
fn tools_question() -> String {
    format!(
        "for tool in {}; do if command -v \"$tool\" >/dev/null 2>&1; then echo \"+$tool\"; else echo \"-$tool\"; fi; done # heph-tools-probe",
        TOOLS.join(" ")
    )
}

/// Read what the question printed. Nothing for any line that is not one of the list, so that a
/// tool is never said to be there or not on what an image printed beyond the question.
fn read_tools(printed: &str) -> Option<Vec<(String, bool)>> {
    let found: Vec<(String, bool)> = TOOLS
        .iter()
        .filter_map(|tool| {
            printed
                .lines()
                .find_map(|line| match line.split_at_checked(1)? {
                    ("+", name) if name == *tool => Some(((*tool).to_owned(), true)),
                    ("-", name) if name == *tool => Some(((*tool).to_owned(), false)),
                    _ => None,
                })
        })
        .collect();
    (found.len() == TOOLS.len()).then_some(found)
}

/// Ask the run's image which of the list of tools it has, once, and keep the answer for the
/// prompt. Nothing is kept where nothing is contained or the image could not be asked: the
/// agent is then told nothing of its tools, which is better than a guess.
pub fn probe_tools() {
    let found = heph::container::probe(&["sh", "-c", &tools_question()])
        .ok()
        .flatten()
        .filter(|probed| probed.code == Some(0))
        .and_then(|probed| read_tools(&probed.stdout));
    *FOUND
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = found;
}

/// The gates of the manifest that would be left to their check for want of a variable the run
/// lacks, each with the names of what it lacks. Only a gate that names a check is ever left, and
/// a secret is not asked about, because the executor holds those apart from its environment: a
/// gate that needs one is never said to be left. Names only, never a value.
fn deferred_gates(
    manifest: &Manifest,
    lookup: &impl Fn(&str) -> Option<String>,
) -> Vec<(String, Vec<String>)> {
    manifest
        .gates
        .iter()
        .filter(|(_, gate)| gate.ci_check.is_some())
        .filter_map(|(name, gate)| {
            let lacks: Vec<String> = gate
                .requires
                .iter()
                .filter(|(_, kind)| **kind == heph::manifest::Requirement::Env)
                .filter(|(variable, _)| {
                    let value = declared(variable, lookup).unwrap_or_else(|| lookup(variable));
                    value.is_none_or(|value| value.is_empty())
                })
                .map(|(variable, _)| variable.clone())
                .collect();
            (!lacks.is_empty()).then(|| (name.clone(), lacks))
        })
        .collect()
}

/// What this run provides, from what the executor knows now: whether the run's database was
/// started (and not whether its repository wanted one), whether its network is limited, which
/// gates it cannot run, and what its image was found to have.
#[must_use]
pub fn provides(manifest: Option<&Manifest>, lookup: impl Fn(&str) -> Option<String>) -> Provides {
    Provides {
        database: has_database(&lookup),
        limited_network: heph::container::active().then(heph::container::limited_network),
        deferred: manifest.map_or_else(Vec::new, |manifest| deferred_gates(manifest, &lookup)),
        tools: FOUND
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone(),
    }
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

    fn everything() -> Provides {
        Provides {
            database: true,
            limited_network: Some(true),
            deferred: vec![("test".to_owned(), vec!["DATABASE_URL".to_owned()])],
            tools: Some(
                [
                    "node",
                    "npm",
                    "psql",
                    "just",
                    "cargo-nextest",
                    "curl",
                    "git",
                ]
                .iter()
                .map(|name| ((*name).to_owned(), matches!(*name, "node" | "npm" | "git")))
                .collect(),
            ),
        }
    }

    #[test]
    fn a_run_with_a_database_and_the_limited_network_is_told_the_variable_and_the_limit() {
        let text = provides_section(&everything());

        assert!(text.contains("`DATABASE_URL`"), "{text}");
        assert!(text.contains("start the repository's own server"), "{text}");
        assert!(text.contains("limited to a list of hosts"), "{text}");
        assert!(text.contains("others are refused"), "{text}");
    }

    #[test]
    fn a_run_with_neither_is_told_of_neither() {
        let text = provides_section(&Provides::default());

        assert_eq!(text, "");
    }

    #[test]
    fn a_run_without_a_database_is_not_told_of_one() {
        let text = provides_section(&Provides {
            database: false,
            ..everything()
        });

        assert!(!text.contains("DATABASE_URL` holds"), "{text}");
        assert!(
            !text.contains("start the repository's own server"),
            "{text}"
        );
        assert!(text.contains("limited to a list of hosts"), "{text}");
    }

    #[test]
    fn an_open_network_is_said_to_be_open() {
        let text = provides_section(&Provides {
            limited_network: Some(false),
            ..Provides::default()
        });

        assert!(text.contains("network is open"), "{text}");
        assert!(!text.contains("limited"), "{text}");
    }

    #[test]
    fn a_deferred_gate_is_named_with_what_it_lacks_and_is_not_owed() {
        let text = provides_section(&everything());

        assert!(text.contains("`test` (needs DATABASE_URL)"), "{text}");
        assert!(text.contains("do not wait for"), "{text}");
        assert!(text.contains("owed"), "{text}");
        assert!(
            !provides_section(&Provides {
                deferred: vec![],
                ..everything()
            })
            .contains("do not wait for")
        );
    }

    #[test]
    fn the_tools_the_image_has_and_lacks_are_listed_apart() {
        let text = provides_section(&everything());

        assert!(text.contains("has node, npm, git"), "{text}");
        assert!(
            text.contains("lacks psql, just, cargo-nextest, curl"),
            "{text}"
        );
        assert!(
            !provides_section(&Provides {
                tools: None,
                ..everything()
            })
            .contains("has node")
        );
    }

    #[test]
    fn the_paragraph_is_a_few_hundred_bytes_at_most() {
        let text = provides_section(&everything());

        println!("the fullest paragraph is {} bytes", text.len());
        assert!(text.len() <= 800, "{} bytes: {text}", text.len());
        assert_ne!(text, "");
    }

    #[test]
    fn what_the_image_printed_is_read_only_when_it_answered_for_every_tool() {
        let whole = "+node\n-npm\n+psql\n-just\n-cargo-nextest\n+curl\n+git\n";
        let read = read_tools(whole).expect("an answer");
        assert_eq!(read.len(), TOOLS.len());
        assert!(read.contains(&("npm".to_owned(), false)));
        assert!(read.contains(&("psql".to_owned(), true)));

        assert_eq!(read_tools("+node\n"), None);
        assert_eq!(read_tools(""), None);
    }

    const GATES: &str = r#"schema_version = 0

[components.app]
root = "."
paths = ["**"]

[gates.left]
run = ["true"]
timeout_seconds = 5
ci_check = "left"
[gates.left.requires]
HEPH_TEST_LACKED = "env"

[gates.never-left]
run = ["true"]
timeout_seconds = 5
[gates.never-left.requires]
HEPH_TEST_LACKED = "env"

[gates.has-it]
run = ["true"]
timeout_seconds = 5
ci_check = "has-it"
[gates.has-it.requires]
HEPH_TEST_HELD = "env"
"#;

    #[test]
    fn only_a_gate_that_names_a_check_and_lacks_a_variable_is_said_to_be_left() {
        let held = |name: &str| (name == "HEPH_TEST_HELD").then(|| "a value".to_owned());

        let left = deferred_gates(&of(GATES), &held);

        assert_eq!(
            left,
            vec![("left".to_owned(), vec!["HEPH_TEST_LACKED".to_owned()])]
        );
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
