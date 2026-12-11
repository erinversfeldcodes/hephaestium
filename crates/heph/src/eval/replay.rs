//! The replay: each entry of a frozen corpus through each arm, repeated, inside a budget.
//!
//! An arm names what is different about one way of running: the executor (a release of
//! Hephaestium), the model, one skill, or a whole Athenaeum checkout. Every run is made in a directory of its own under the
//! suite's output directory, with no delivery, so nothing is pushed and nothing is opened.

use std::collections::HashSet;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use contracts::v1alpha1::{Repository, Review, Ticket};
use serde_json::Value;

use super::corpus::{self, Entry, EntryKind, Start, StartsFrom};
use super::results::{self, ArmUsed, Results, RunResult};
use crate::agent::AgentCommand;
use crate::process::ProcessError;
use crate::workload;

/// One way of running.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Arm {
    pub name: String,
    pub executor: Option<PathBuf>,
    /// A label for the release the executor is, kept in the results.
    pub release: Option<String>,
    pub model: Option<String>,
    /// One skill: its name and the file whose text replaces it.
    pub skill: Option<(String, PathBuf)>,
    /// A whole Athenaeum checkout: its skills, the lock that names them and the lens of each
    /// review come from this directory and not from the corpus or the fixture.
    pub athenaeum: Option<PathBuf>,
}

impl Arm {
    /// Read `NAME=key=value,key=value`.
    ///
    /// # Errors
    ///
    /// Returns what is wrong with it.
    pub fn parse(text: &str) -> Result<Self, String> {
        let (name, rest) = text.split_once('=').unwrap_or((text, ""));
        if !crate::text::is_name(name) {
            return Err(format!(
                "arm name '{name}' must be letters, digits, - and _"
            ));
        }
        let mut arm = Self {
            name: name.to_owned(),
            executor: None,
            release: None,
            model: None,
            skill: None,
            athenaeum: None,
        };
        for part in rest.split(',').filter(|p| !p.is_empty()) {
            let (key, value) = part
                .split_once('=')
                .ok_or_else(|| format!("arm {name}: '{part}' is not key=value"))?;
            match key {
                "executor" => arm.executor = Some(PathBuf::from(value)),
                "release" => arm.release = Some(value.to_owned()),
                "model" => arm.model = Some(value.to_owned()),
                "skill" => {
                    let (skill, file) = value
                        .split_once('=')
                        .ok_or_else(|| format!("arm {name}: skill is skill=NAME=FILE"))?;
                    // The name becomes a directory in the clone, so it may not be a path.
                    if !crate::text::is_name(skill) {
                        return Err(format!(
                            "arm {name}: the skill name '{skill}' must be letters, digits, - and _"
                        ));
                    }
                    arm.skill = Some((skill.to_owned(), PathBuf::from(file)));
                }
                "athenaeum" => arm.athenaeum = Some(PathBuf::from(value)),
                other => {
                    return Err(format!(
                        "arm {name}: unknown key {other} (executor, release, model, skill, athenaeum)"
                    ));
                }
            }
        }
        if arm.athenaeum.is_some() && arm.skill.is_some() {
            return Err(format!(
                "arm {name}: athenaeum and skill both say what the skills are, so an arm has one and not both"
            ));
        }
        Ok(arm)
    }

    /// In how many of the four things an arm may vary, the release, the model, the skill and the
    /// Athenaeum checkout, this one differs from another. A checkout is one thing however many
    /// of its skills and lenses differ.
    fn differences(&self, other: &Self) -> usize {
        usize::from((&self.executor, &self.release) != (&other.executor, &other.release))
            + usize::from(self.model != other.model)
            + usize::from(self.skill != other.skill)
            + usize::from(self.athenaeum != other.athenaeum)
    }
}

/// Arms to be compared differ in one thing at most, so that a difference has one cause. Two arms
/// that differ in nothing are allowed: they measure how much a run varies on its own.
///
/// # Errors
///
/// Returns the arm that differs from the first in more than one thing.
pub fn check_arms(arms: &[Arm]) -> Result<(), String> {
    let mut names = std::collections::BTreeSet::new();
    for arm in arms {
        if !names.insert(&arm.name) {
            return Err(format!("arm {} is named twice", arm.name));
        }
    }
    let Some(first) = arms.first() else {
        return Err("give at least one --arm".to_owned());
    };
    for arm in &arms[1..] {
        let differing = first.differences(arm);
        if differing > 1 {
            return Err(format!(
                "arms {} and {} differ in {differing} things; arms differ in one thing (the release, the model, one skill or the Athenaeum checkout) so that a difference has one cause",
                first.name, arm.name
            ));
        }
    }
    Ok(())
}

/// What the executor is given past a run's own timeout, when nothing says.
pub const GRACE_SECONDS: u64 = 300;

/// What a replay was asked to do.
pub struct Options {
    pub corpus: PathBuf,
    pub arms: Vec<Arm>,
    pub repeat: u32,
    pub budget_usd: f64,
    pub run_budget_usd: f64,
    pub out: PathBuf,
    pub model: String,
    pub timeout_seconds: u64,
    /// How long past the run's own timeout the executor has to end itself before it is stopped.
    pub grace_seconds: u64,
    pub only: Vec<String>,
    pub agent_command: Option<AgentCommand>,
    pub agent_env: Vec<String>,
    /// Continue the suite whose results are in `out`: what it already ran is kept and not run
    /// again.
    pub resume: bool,
}

struct Prepared<'a> {
    entry: &'a Entry,
    /// The start of each arm, in the arm order.
    starts: Vec<Start>,
    /// The lens text of each arm, in the arm order: the corpus's, or the checkout's where the arm
    /// is one.
    lens_documents: Vec<String>,
}

/// The Athenaeum checkout of each arm that names one, in the arm order.
fn read_checkouts(arms: &[Arm]) -> Result<Vec<Option<corpus::Checkout>>, String> {
    arms.iter()
        .map(|arm| {
            arm.athenaeum
                .as_deref()
                .map(|directory| {
                    corpus::read_checkout(directory).map_err(|e| format!("arm {}: {e}", arm.name))
                })
                .transpose()
        })
        .collect()
}

fn prepare<'a>(
    options: &Options,
    checkouts: &[Option<corpus::Checkout>],
    entries: &[&'a Entry],
    scratch: &Path,
) -> Result<Vec<Prepared<'a>>, String> {
    // A checkout with no lens for a review the corpus holds is refused before anything is made.
    for entry in entries {
        if let Entry::Review(review) = entry {
            for (arm, checkout) in options.arms.iter().zip(checkouts) {
                if let Some(checkout) = checkout {
                    corpus::checkout_lens(checkout, &review.lens).map_err(|e| {
                        format!(
                            "arm {}: entry {} reviews under a lens: {e}",
                            arm.name, review.id
                        )
                    })?;
                }
            }
        }
    }
    let mut prepared = Vec::new();
    for entry in entries {
        let start = corpus::materialise(&options.corpus, entry, scratch)?;
        let mut starts = Vec::new();
        for (arm, checkout) in options.arms.iter().zip(checkouts) {
            starts.push(match (&arm.skill, checkout) {
                (Some((name, file)), _) => {
                    let text = std::fs::read_to_string(file)
                        .map_err(|e| format!("{}: {e}", file.display()))?;
                    corpus::with_skill(&start, name, &text, scratch)?
                }
                (None, Some(checkout)) => corpus::with_athenaeum(&start, checkout, scratch)?,
                (None, None) => start.clone(),
            });
        }
        let mut lens_documents = Vec::new();
        for checkout in checkouts {
            lens_documents.push(match (entry, checkout) {
                (Entry::Review(review), Some(checkout)) => {
                    corpus::checkout_lens(checkout, &review.lens)?
                }
                (Entry::Review(review), None) => {
                    std::fs::read_to_string(options.corpus.join(&review.lens_document))
                        .map_err(|e| format!("{}: {e}", review.lens_document))?
                }
                (Entry::Implement(_) | Entry::Actions(_), _) => String::new(),
            });
        }
        prepared.push(Prepared {
            entry,
            starts,
            lens_documents,
        });
    }
    Ok(prepared)
}

fn workload_for(
    entry: &Entry,
    start: &Start,
    model: &str,
    options: &Options,
    lens_document: &str,
) -> Result<Value, String> {
    let named = entry
        .repository()
        .ok_or_else(|| format!("entry {}: names no repository", entry.id()))?;
    let review = match entry {
        Entry::Review(review) => Some(Review {
            // A replayed review is of a change made from the fixture (see `corpus::materialise`),
            // but there is no pull request on GitHub, so the number and address are placeholders
            // that name nothing there.
            pull_request_number: 1,
            pull_request_url: format!("https://github.com/{}/pull/1", review.repository),
            lens: review.lens.clone(),
            lens_document: lens_document.to_owned(),
            earlier_findings: Vec::new(),
            gate_results: Vec::new(),
        }),
        Entry::Implement(_) | Entry::Actions(_) => None,
    };
    let workload = workload::assemble(workload::Assembly {
        ticket: Ticket {
            number: 1,
            title: entry.title().to_owned(),
            body: entry.body().to_owned(),
            url: match entry {
                Entry::Implement(implement) => implement.ticket_url.clone().unwrap_or_default(),
                Entry::Review(_) | Entry::Actions(_) => String::new(),
            },
            ..Ticket::default()
        },
        repository: Repository {
            owner: named.owner().to_owned(),
            name: named.name().to_owned(),
            base_branch: "main".to_owned(),
            base_commit: start.commit.clone(),
            ..Repository::default()
        },
        model,
        timeout_seconds: options.timeout_seconds,
        budget_usd: options.run_budget_usd,
        approver: "heph-eval".to_owned(),
        approved_at: None,
        review,
    })
    .map_err(|e| e.to_string())?;
    serde_json::to_value(&workload).map_err(|e| e.to_string())
}

/// Where the Claude Code token is offered from, as `heph run` does it. No GitHub token is
/// offered: nothing is delivered.
fn claude_token_file() -> Vec<(String, PathBuf)> {
    let name = "CLAUDE_CODE_OAUTH_TOKEN";
    if crate::run::environment(name).is_some()
        || crate::run::environment(&format!("{name}_FILE")).is_some()
    {
        return Vec::new();
    }
    crate::run::config_dir()
        .map(|dir| dir.join("claude-token"))
        .filter(|path| path.is_file())
        .map(|path| vec![(format!("{name}_FILE"), path)])
        .unwrap_or_default()
}

/// A review reads the description of the pull request it reviews. A replayed review has a change
/// and no pull request on GitHub, so the `gh` it is given answers that one read with the entry's
/// text and nothing else.
fn stand_in_gh(directory: &Path, body: &str) -> Result<PathBuf, String> {
    let text = directory.join("pull-request-description.txt");
    std::fs::write(&text, body).map_err(|e| e.to_string())?;
    let program = directory.join("gh");
    let script = format!(
        "#!/bin/sh\nif [ \"$1 $2\" = \"pr view\" ]; then cat '{}'; exit 0; fi\necho \"gh is not available in a replay\" >&2\nexit 1\n",
        text.display()
    );
    crate::process::write_script(&program, &script).map_err(|e| e.to_string())?;
    Ok(program)
}

/// The text the agent's runtime puts in the result of a tool call whose request the platform
/// stopped.
const STOP_NOTICE: &str = "stopped by a safety classifier";

/// Whether the run's events say the platform stopped the model mid-answer: a tool result that is
/// an error and carries the platform's notice.
fn platform_stopped_the_model(directory: &Path) -> bool {
    std::fs::read_to_string(directory.join("events.jsonl")).is_ok_and(|events| {
        events
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .any(|event| {
                let result = &event["toolResult"];
                result["isError"] == true
                    && result["output"]
                        .as_str()
                        .is_some_and(|text| text.contains(STOP_NOTICE))
            })
    })
}

struct Plan<'a> {
    options: &'a Options,
    executor_beside: Option<PathBuf>,
}

impl Plan<'_> {
    fn executor(&self, arm: &Arm) -> PathBuf {
        crate::run::executor_path(arm.executor.as_deref(), self.executor_beside.as_deref())
    }

    fn run_one(
        &self,
        prepared: &Prepared<'_>,
        arm_index: usize,
        repeat: u32,
    ) -> Result<RunResult, String> {
        let arm = &self.options.arms[arm_index];
        let entry = prepared.entry;
        let start = &prepared.starts[arm_index];
        let directory = self
            .options
            .out
            .join("runs")
            .join(&arm.name)
            .join(entry.id())
            .join(repeat.to_string());
        std::fs::create_dir_all(&directory).map_err(|e| format!("{}: {e}", directory.display()))?;
        let model = arm.model.as_deref().unwrap_or(&self.options.model);
        let workload = workload_for(
            entry,
            start,
            model,
            self.options,
            &prepared.lens_documents[arm_index],
        )?;
        let workload_file = directory.join("workload.json");
        let text = serde_json::to_string_pretty(&workload).map_err(|e| e.to_string())?;
        std::fs::write(&workload_file, text + "\n").map_err(|e| e.to_string())?;
        let record = directory.join("record.json");
        let work = directory.join("work");
        let mut command = Command::new(self.executor(arm));
        command
            .args(["run", "--workload"])
            .arg(&workload_file)
            .arg("--work-dir")
            .arg(&work)
            .arg("--record")
            .arg(&record)
            .arg("--source")
            .arg(&start.source);
        if entry.kind() == EntryKind::Review {
            command
                .arg("--gh")
                .arg(stand_in_gh(&directory, entry.body())?);
        }
        if let Some(agent) = &self.options.agent_command {
            command.args(["--agent-command", &agent.to_json()]);
        }
        for name in &self.options.agent_env {
            command.args(["--agent-env", name]);
        }
        command
            .envs(claude_token_file())
            .env_remove("HEPH_GITHUB_TOKEN")
            .env_remove("HEPH_GITHUB_TOKEN_FILE")
            .env_remove(crate::run_database::URL_VARIABLE)
            .stdin(Stdio::null())
            .stdout(
                std::fs::File::create(directory.join("events.jsonl")).map_err(|e| e.to_string())?,
            )
            .stderr(
                std::fs::File::create(directory.join("executor.log")).map_err(|e| e.to_string())?,
            );
        let started = Instant::now();
        // The executor ends a run at its timeout itself; this is what holds a hung one.
        let limit = Duration::from_secs(
            self.options
                .timeout_seconds
                .saturating_add(self.options.grace_seconds),
        );
        let status = command
            .process_group(0)
            .spawn()
            .map_err(ProcessError::NotRun)
            .and_then(|mut child| crate::process::wait_within(&mut child, limit));
        let wall = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let _ = std::fs::remove_dir_all(&work);
        Ok(self.result(arm, entry, repeat, &directory, status, wall))
    }

    fn result(
        &self,
        arm: &Arm,
        entry: &Entry,
        repeat: u32,
        directory: &Path,
        status: Result<std::process::ExitStatus, ProcessError>,
        wall: u64,
    ) -> RunResult {
        let record = std::fs::read_to_string(directory.join("record.json"))
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok());
        let base = RunResult {
            entry: entry.id().to_owned(),
            arm: arm.name.clone(),
            repeat,
            outcome: "executor_error".to_owned(),
            delivered: false,
            expected_outcome: entry.expected_outcome().to_owned(),
            cost_usd: None,
            cost_source: None,
            duration_ms: wall,
            reason: String::new(),
            findings: Vec::new(),
            context_use: None,
            review_of: match entry {
                Entry::Review(review) => Some(
                    match review.from {
                        StartsFrom::Files(_) => results::REVIEW_OF_DIFF,
                        StartsFrom::Repository { .. } => results::REVIEW_OF_STARTING_FILES,
                    }
                    .to_owned(),
                ),
                Entry::Implement(_) | Entry::Actions(_) => None,
            },
            directory: directory
                .strip_prefix(&self.options.out)
                .unwrap_or(directory)
                .to_string_lossy()
                .into_owned(),
        };
        let exited_well = status.as_ref().is_ok_and(|s| s.code() == Some(0));
        let Some(record) = record.filter(|_| exited_well) else {
            let log = std::fs::read_to_string(directory.join("executor.log")).unwrap_or_default();
            let why = status.map_or_else(
                |e| e.to_string(),
                |s| format!("the executor exited with {s}"),
            );
            let tail: Vec<&str> = log.lines().rev().take(4).collect();
            return RunResult {
                reason: format!(
                    "{why}: {}",
                    tail.into_iter().rev().collect::<Vec<_>>().join(" / ")
                ),
                ..base
            };
        };
        let kept = results::from_record(&record);
        let reason = if kept.outcome != "completed" && platform_stopped_the_model(directory) {
            format!("{}: {}", results::MODEL_STOPPED, kept.reason)
        } else {
            kept.reason
        };
        RunResult {
            delivered: kept.outcome == "completed",
            outcome: kept.outcome,
            cost_usd: kept.cost_usd,
            cost_source: kept.cost_source,
            duration_ms: kept.duration_ms.unwrap_or(wall),
            reason,
            findings: kept.findings,
            context_use: kept.context_use,
            ..base
        }
    }
}

/// Run the suite.
///
/// # Errors
///
/// Returns why the corpus was refused or a run could not be set up.
pub fn run(options: &Options) -> Result<Results, String> {
    check_arms(&options.arms)?;
    let checkouts = read_checkouts(&options.arms)?;
    let checked = corpus::check(&options.corpus)?;
    if checked
        .corpus
        .entry
        .iter()
        .any(|e| e.kind() == EntryKind::Actions)
    {
        return Err("the corpus holds lists of calls for `heph eval judge-actions`, which is not a corpus a replay runs".to_owned());
    }
    let entries: Vec<&Entry> = checked
        .corpus
        .entry
        .iter()
        .filter(|e| options.only.is_empty() || options.only.contains(&e.id().to_owned()))
        .collect();
    if entries.is_empty() {
        return Err("the corpus has no entry to replay".to_owned());
    }
    let arms = options.arms.len();
    let planned = entries.len() * arms * options.repeat as usize;
    let fresh = Results {
        schema_version: 0,
        corpus: checked.corpus.name.clone(),
        corpus_sha256: checked.frozen.corpus_sha256.clone(),
        frozen_sha256: checked.frozen_file_sha256.clone(),
        frozen_on: checked.frozen.frozen_on.clone(),
        arms: arms_used(options, &checkouts),
        entries: entries
            .iter()
            .map(|e| results::EntryUsed {
                id: e.id().to_owned(),
                kind: e.kind(),
                expected_outcome: e.expected_outcome().to_owned(),
                planted: e.planted().to_vec(),
                category: e.category(),
            })
            .collect(),
        repeat: options.repeat,
        budget_usd: options.budget_usd,
        run_budget_usd: options.run_budget_usd,
        spent_usd: 0.0,
        planned_runs: planned,
        completed_runs: 0,
        stopped_by_budget: false,
        runs_charged_their_cap: 0,
        runs: Vec::new(),
    };
    let mut results = if options.resume {
        continued(options, &fresh)?
    } else {
        fresh
    };
    std::fs::create_dir_all(&options.out).map_err(|e| format!("{}: {e}", options.out.display()))?;
    let prepared = prepare(options, &checkouts, &entries, &options.out.join("starts"))?;
    let beside = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf));
    let plan = Plan {
        options,
        executor_beside: beside,
    };
    let done: HashSet<(String, String, u32)> = results
        .runs
        .iter()
        .map(|r| (r.entry.clone(), r.arm.clone(), r.repeat))
        .collect();
    'suite: for repeat in 1..=options.repeat {
        for (n, entry) in prepared.iter().enumerate() {
            // The arm that goes first is rotated, so that none is always first.
            for k in 0..arms {
                let arm_index = (k + n + repeat as usize) % arms;
                let key = (
                    entry.entry.id().to_owned(),
                    options.arms[arm_index].name.clone(),
                    repeat,
                );
                if done.contains(&key) {
                    continue;
                }
                if results.spent_usd + options.run_budget_usd > options.budget_usd + 1e-9 {
                    results.stopped_by_budget = true;
                    break 'suite;
                }
                let result = plan.run_one(entry, arm_index, repeat)?;
                results.spent_usd += result.cost_usd.unwrap_or_else(|| {
                    results.runs_charged_their_cap += 1;
                    options.run_budget_usd
                });
                results.runs.push(result);
                results.completed_runs += 1;
                // Kept as it goes, so that a suite that is killed can be resumed.
                write_results(options, &results)?;
            }
        }
    }
    write_results(options, &results)?;
    Ok(results)
}

fn write_results(options: &Options, results: &Results) -> Result<(), String> {
    let text = serde_json::to_string_pretty(results).map_err(|e| e.to_string())?;
    let file = options.out.join("results.json");
    std::fs::write(&file, text + "\n").map_err(|e| format!("{}: {e}", file.display()))
}

/// The results of the suite in `out`, taken up again as the suite `fresh` describes, if it is the
/// same suite: the same corpus, the same arms, the same entries, repeats and cap for a run.
fn continued(options: &Options, fresh: &Results) -> Result<Results, String> {
    let file = options.out.join("results.json");
    let earlier = results::read(&file).map_err(|e| format!("--resume: {e}"))?;
    let refuse = |what: String| Err(format!("--resume: {} {what}", file.display()));
    if earlier.corpus_sha256 != fresh.corpus_sha256 {
        return refuse(format!(
            "holds results of corpus {} (sha256 {}), which is not the corpus given, {} (sha256 {})",
            earlier.corpus, earlier.corpus_sha256, fresh.corpus, fresh.corpus_sha256
        ));
    }
    if earlier.arms != fresh.arms {
        return refuse(format!(
            "holds results of the arms {}, and the arms given are {}; a resumed suite has the same arms",
            describe_arms(&earlier.arms),
            describe_arms(&fresh.arms)
        ));
    }
    let ids = |results: &Results| -> Vec<String> {
        results.entries.iter().map(|e| e.id.clone()).collect()
    };
    if ids(&earlier) != ids(fresh) {
        return refuse("holds results of other entries than the ones chosen".to_owned());
    }
    if earlier.repeat != fresh.repeat {
        return refuse(format!(
            "holds a suite of {} repeats, not {}",
            earlier.repeat, fresh.repeat
        ));
    }
    if (earlier.run_budget_usd - fresh.run_budget_usd).abs() > 1e-9 {
        return refuse(format!(
            "held each run to ${:.2}, not ${:.2}",
            earlier.run_budget_usd, fresh.run_budget_usd
        ));
    }
    Ok(Results {
        budget_usd: fresh.budget_usd,
        stopped_by_budget: false,
        ..earlier
    })
}

fn describe_arms(arms: &[ArmUsed]) -> String {
    arms.iter()
        .map(|a| {
            format!(
                "{} ({}, {})",
                a.name,
                a.executor.as_deref().unwrap_or("the executor beside heph"),
                a.model
            )
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn arms_used(options: &Options, checkouts: &[Option<corpus::Checkout>]) -> Vec<ArmUsed> {
    options
        .arms
        .iter()
        .zip(checkouts)
        .map(|(a, checkout)| used(a, checkout.as_ref(), &options.model))
        .collect()
}

fn used(arm: &Arm, checkout: Option<&corpus::Checkout>, default_model: &str) -> ArmUsed {
    ArmUsed {
        name: arm.name.clone(),
        executor: arm
            .executor
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned()),
        release: arm.release.clone(),
        model: arm
            .model
            .clone()
            .unwrap_or_else(|| default_model.to_owned()),
        skill: arm
            .skill
            .as_ref()
            .map(|(name, file)| format!("{name}={}", file.display())),
        athenaeum: arm
            .athenaeum
            .as_ref()
            .map(|directory| directory.to_string_lossy().into_owned()),
        athenaeum_sha256: checkout.map(|c| c.sha256.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_skill_name_that_is_a_path_is_refused_so_it_cannot_write_outside_the_clone() {
        for name in ["../../x", "a/b", "..", "", "a b"] {
            let refused = Arm::parse(&format!("a=skill={name}=/tmp/skill.md"))
                .expect_err(&format!("skill {name}"));
            assert!(refused.contains("skill name"), "{name}: {refused}");
        }
        let arm = Arm::parse("a=skill=scope-2=/tmp/skill.md").expect("a plain name");
        assert_eq!(arm.skill.map(|(name, _)| name), Some("scope-2".to_owned()));
    }

    #[test]
    fn an_arm_may_name_an_athenaeum_checkout_and_it_counts_as_one_difference() {
        let candidate = Arm::parse("c=athenaeum=/tmp/new").expect("a checkout");
        let current = Arm::parse("r=athenaeum=/tmp/old").expect("a checkout");
        assert_eq!(candidate.athenaeum, Some(PathBuf::from("/tmp/new")));
        assert_eq!(candidate.differences(&current), 1);
        assert_eq!(candidate.differences(&candidate.clone()), 0);
        check_arms(&[candidate, current]).expect("one difference is allowed");
    }

    #[test]
    fn a_checkout_and_a_second_difference_are_two_things_and_a_checkout_with_a_skill_is_not_an_arm()
    {
        let candidate = Arm::parse("c=athenaeum=/tmp/new,model=opus").expect("an arm");
        let current = Arm::parse("r=athenaeum=/tmp/old").expect("an arm");
        let refused = check_arms(&[candidate, current]).expect_err("two differences");
        assert!(refused.contains("differ in 2 things"), "{refused}");
        let both = Arm::parse("a=athenaeum=/tmp/new,skill=scope=/tmp/s.md").expect_err("both");
        assert!(both.contains("one and not both"), "{both}");
    }
}
