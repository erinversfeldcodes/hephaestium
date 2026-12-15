//! Checking a manifest against the schema.
//!
//! The schema is not written here. It is compiled in from the Athenaeum tag
//! this crate pins, and the same tag's cases are run as this crate's tests,
//! so the rules enforced are the rules published, and a disagreement between
//! the two fails the build.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use jsonschema::Validator;
use serde::Deserialize;

use crate::schema;
pub use crate::schema::{Invalid, Violation};

/// Where a managed repository keeps its manifest, relative to its root.
pub const DEFAULT_PATH: &str = ".athenaeum/manifest.toml";

/// A manifest that has passed the schema, read for what the commands need.
///
/// This holds only the parts something reads today. The schema is the
/// definition of a manifest, so a key this does not name is still valid.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Manifest {
    /// How to enter the repository's pinned toolchain.
    pub toolchain: Option<Toolchain>,
    /// The buildable parts of the repository, by name.
    pub components: BTreeMap<String, Component>,
    /// The gates, by name.
    #[serde(default)]
    pub gates: BTreeMap<String, Gate>,
    /// The steps that prepare a fresh workspace so the gates can run in it,
    /// in the order they run.
    #[serde(default)]
    pub bootstrap: Vec<BootstrapStep>,
    /// How the repository names the branch a ticket's work goes on.
    pub branch: Option<BranchConvention>,
    /// A stack a run can start, reach, drive with one journey and stop, to prove a change by
    /// using it. Absent means the repository has none.
    pub stack: Option<Stack>,
    /// The worker image the repository's runs happen in, when it has one of its own. Absent
    /// means the worker's own image.
    pub worker: Option<Worker>,
}

/// The repository's own worker image.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Worker {
    /// A registry-qualified OCI reference with a tag or an `@sha256:` digest.
    pub image: String,
}

/// A stack a repository can run to prove a change by using it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Stack {
    /// Starts it, and returns once it is started.
    pub start: Vec<String>,
    /// Exits zero once the stack can be reached.
    pub ready: Vec<String>,
    /// How long the stack has, once started, to be reached.
    pub ready_timeout_seconds: u64,
    /// Stops it and removes what it left.
    pub stop: Vec<String>,
    /// How long `start` and `stop` may each run.
    pub timeout_seconds: u64,
    /// The services the machine running it must be able to provide.
    #[serde(default)]
    pub services: Vec<String>,
    /// The environment variables it needs, by name.
    #[serde(default)]
    pub requires: BTreeMap<String, Requirement>,
    /// The one journey a run completes through it.
    pub journey: Journey,
}

/// The journey a run completes through a stack.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Journey {
    /// The program and its arguments.
    pub run: Vec<String>,
    /// How long it may run.
    pub timeout_seconds: u64,
    /// Globs for the files it leaves as proof of what it did.
    pub evidence: Vec<String>,
}

/// The repository's own way of naming a ticket's branch.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct BranchConvention {
    /// The name, with `{key}` for the ticket's key and, optionally, `{slug}` for a slug of its
    /// title. Absent means the reader's default.
    pub template: Option<String>,
}

/// One step of preparing a fresh workspace.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct BootstrapStep {
    /// The program and its arguments.
    pub run: Vec<String>,
    /// The directory it runs in, relative to the repository root. Absent
    /// means the root.
    pub root: Option<String>,
    /// How long it may run before it is stopped.
    pub timeout_seconds: u64,
}

/// One buildable part of the repository.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Component {
    /// The directory its commands run in.
    pub root: String,
    /// The Athenaeum pack that holds its stack's knowledge, and so the lens a
    /// change to it is reviewed under.
    pub pack: Option<String>,
    /// Globs for the files that belong to it.
    pub paths: Vec<String>,
    /// Its format and lint checks, each a command that changes nothing and
    /// fails on a finding.
    #[serde(default)]
    pub lint: Vec<Vec<String>>,
    /// The command that runs the tests of only the changed files, which are
    /// appended to it as arguments. Absent means the component has none.
    pub test_changed: Option<Vec<String>>,
}

/// How to enter the repository's pinned toolchain.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Toolchain {
    /// Put in front of every command.
    pub wrapper: Vec<String>,
    /// When this variable is set, the caller is already inside the toolchain
    /// and the wrapper is left off.
    pub inside_env: Option<String>,
}

/// A command that decides whether a change may proceed.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Gate {
    /// The program and its arguments.
    pub run: Vec<String>,
    /// The gate applies only to a change that touches a matching file.
    pub when_paths: Option<Vec<String>>,
    /// How long it may run before it is stopped.
    pub timeout_seconds: u64,
    /// How it reports.
    pub result: Option<ResultKind>,
    /// The environment variables it needs, by name.
    #[serde(default)]
    pub requires: BTreeMap<String, Requirement>,
    /// The check on a pull request that exercises the same work. A runner that cannot
    /// run the gate where it is may leave it to that check.
    pub ci_check: Option<String>,
}

/// What a gate needs from its environment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum Requirement {
    /// A variable that must be set and non-empty.
    #[serde(rename = "env")]
    Env,
    /// The same, and its value must never be printed or logged.
    #[serde(rename = "secret")]
    Secret,
}

/// How a gate reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum ResultKind {
    /// Zero is a pass.
    #[serde(rename = "exit-code")]
    ExitCode,
    /// The command also writes a JSON object to its standard output.
    #[serde(rename = "json")]
    Json,
}

/// The pinned schema, compiled once.
static VALIDATOR: LazyLock<Validator> =
    LazyLock::new(|| schema::compile(athenaeum::manifest::SCHEMA));

/// Check the text of a manifest against the schema.
///
/// # Errors
///
/// Returns why the manifest is not valid: either the text is not TOML, or it
/// is and breaks one or more rules, each reported with where and why.
pub fn check(text: &str) -> Result<(), Invalid> {
    schema::validate(&VALIDATOR, text)
}

/// Check the text of a manifest against the schema and read it.
///
/// # Errors
///
/// Returns why the manifest is not valid.
///
/// # Panics
///
/// Only if the schema accepts a manifest that [`Manifest`] cannot read, which
/// is a defect in this crate and is ruled out by a test that reads every
/// accepted case.
pub fn parse(text: &str) -> Result<Manifest, Invalid> {
    check(text)?;
    Ok(toml::from_str(text).expect("a manifest the schema accepts to be readable as a Manifest"))
}
