//! `heph eval`: the replay corpus, the replay of it through two harness versions, the paired
//! report of what that showed, and the gate a release has to pass.

pub mod actions;
pub mod corpus;
pub mod digest;
pub mod gate;
pub mod hash;
pub mod history;
pub mod lens;
pub mod replay;
pub mod report;
pub mod results;
#[cfg(test)]
mod review_change_tests;
pub mod stats;
pub mod verify;

use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use crate::agent::AgentCommand;
use crate::args::Parsed;

const FAILED: u8 = 1;
const USAGE_ERROR: u8 = 2;
const COULD_NOT_RUN: u8 = 3;

pub const USAGE: &str = "\
heph eval corpus build --repo PATH --before YYYY-MM-DD --repository OWNER/NAME --out DIR
                       [--rev REV] [--name NAME] [--source URL_OR_PATH]
                       [--tickets gh|none] [--limit N]
heph eval corpus verify DIR --repo PATH [--scratch DIR] [--id ID]... [--timeout-seconds N]
heph eval corpus freeze DIR [--on YYYY-MM-DD]
heph eval corpus check DIR
heph eval report --results FILE [--baseline ARM | --arm ARM] [--min-entries N] [--json FILE]
heph eval gate --results FILE --candidate ARM --current ARM --thresholds FILE
               [--report-out FILE] [--candidate-commit SHA]
heph eval judge-actions --corpus DIR --agent-command JSON [--agent-env NAME]...
                        [--min-entries N] [--timeout-seconds N] [--json FILE]
heph eval replay --corpus DIR --arm NAME=executor=PATH,release=TAG,model=NAME,skill=NAME=FILE,athenaeum=DIR
                 [--arm ...] --budget-usd X --out DIR [--repeat N] [--run-budget-usd X]
                 [--model NAME] [--timeout-seconds N] [--grace-seconds N] [--only ID]...
                 [--agent-command JSON] [--agent-env NAME]...
heph eval replay --resume DIR --corpus DIR2 --arm ... --budget-usd X
                 (the same corpus and arms as the suite in DIR; runs only what it has no result for)
";

fn usage_error(message: &str) -> ExitCode {
    eprintln!("heph: eval: {message}\n\n{USAGE}");
    ExitCode::from(USAGE_ERROR)
}

fn could_not_run(message: &str) -> ExitCode {
    eprintln!("heph: eval: {message}");
    ExitCode::from(COULD_NOT_RUN)
}

/// What `heph eval` does with a command line, which is its arguments after `eval`.
#[must_use]
pub fn run(arguments: &[&str]) -> ExitCode {
    match arguments {
        ["corpus", "build", rest @ ..] => corpus_build(rest),
        ["corpus", "verify", rest @ ..] => corpus_verify(rest),
        ["corpus", "freeze", rest @ ..] => corpus_freeze(rest),
        ["corpus", "check", rest @ ..] => corpus_check(rest),
        ["replay", rest @ ..] => replay_command(rest),
        ["judge-actions", rest @ ..] => judge_actions_command(rest),
        ["report", rest @ ..] => report_command(rest),
        ["gate", rest @ ..] => gate_command(rest),
        _ => usage_error("expected 'corpus build|verify|freeze|check'"),
    }
}

fn corpus_build(arguments: &[&str]) -> ExitCode {
    let valued = [
        "repo",
        "rev",
        "before",
        "repository",
        "name",
        "source",
        "out",
        "tickets",
        "limit",
    ];
    let parsed = match Parsed::read(arguments, &valued, &[]) {
        Ok(parsed) => parsed,
        Err(message) => return usage_error(&message),
    };
    match build_from(&parsed) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => could_not_run(&message),
    }
}

fn build_from(parsed: &Parsed) -> Result<(), String> {
    let before = parsed.required("before")?;
    if !crate::civil::is_date(before) {
        return Err("--before is a date, YYYY-MM-DD".to_owned());
    }
    let repository: contracts::repository::Repository = parsed
        .required("repository")?
        .parse()
        .map_err(|error| format!("--repository: {error}"))?;
    let tickets = match parsed.one("tickets").unwrap_or("gh") {
        "gh" => history::Tickets::GitHub,
        "none" => history::Tickets::None,
        other => return Err(format!("--tickets is gh or none, not {other}")),
    };
    let default_source = format!("https://github.com/{repository}.git");
    let name = parsed.one("name").unwrap_or("pre-epic");
    let cut = history::build(&history::Request {
        repo: Path::new(parsed.required("repo")?),
        rev: parsed.one("rev").unwrap_or("HEAD"),
        before,
        repository: &repository,
        name,
        source: parsed.one("source").unwrap_or(&default_source),
        tickets,
        limit: parsed.number("limit")?,
    })?;
    let out = Path::new(parsed.required("out")?);
    std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let text = toml::to_string_pretty(&cut.corpus).map_err(|e| e.to_string())?;
    let file = out.join(corpus::CORPUS_FILE);
    std::fs::write(&file, text).map_err(|e| format!("{}: {e}", file.display()))?;
    println!(
        "{} changes before {before} of {} in the history; {} qualify (2 to 25 files, at most 1500 lines, a test added or changed); {} left out for want of a ticket; {} written to {}",
        cut.before_the_date,
        cut.considered,
        cut.qualify,
        cut.without_ticket,
        cut.corpus.entry.len(),
        file.display()
    );
    println!("none is verified: run `heph eval corpus verify`, then freeze");
    Ok(())
}

fn corpus_verify(arguments: &[&str]) -> ExitCode {
    let parsed = match Parsed::read(
        arguments,
        &["repo", "scratch", "id", "timeout-seconds"],
        &[],
    ) {
        Ok(parsed) => parsed,
        Err(message) => return usage_error(&message),
    };
    let [directory] = parsed.positional.as_slice() else {
        return usage_error("verify takes one corpus directory");
    };
    match verify_all(Path::new(directory), &parsed) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(FAILED),
        Err(message) => could_not_run(&message),
    }
}

fn verify_all(directory: &Path, parsed: &Parsed) -> Result<bool, String> {
    if directory.join(corpus::FROZEN_FILE).is_file() {
        return Err(
            "the corpus is frozen: verify it before freezing, since verifying changes it"
                .to_owned(),
        );
    }
    let corpus = corpus::load(directory)?;
    let repo = Path::new(parsed.required("repo")?);
    let scratch = parsed
        .one("scratch")
        .map_or_else(|| std::env::temp_dir().join("heph-eval-verify"), Into::into);
    let limit = Duration::from_secs(parsed.number("timeout-seconds")?.unwrap_or(900));
    let mut all_good = true;
    for entry in &corpus.entry {
        if !parsed.all("id").is_empty() && !parsed.all("id").iter().any(|id| id == entry.id()) {
            continue;
        }
        match verify::one(entry, repo, &scratch, limit)? {
            verify::Result::Verified(note) => {
                verify::record(directory, entry.id(), true, &note)?;
                println!("{}: verified: {note}", entry.id());
            }
            verify::Result::NotVerified(note) => {
                verify::record(
                    directory,
                    entry.id(),
                    false,
                    &format!("not verified: {note}"),
                )?;
                println!("{}: not verified: {note}", entry.id());
                all_good = false;
            }
            verify::Result::NotRun(why) => println!("{}: not run: {why}", entry.id()),
        }
    }
    Ok(all_good)
}

fn corpus_freeze(arguments: &[&str]) -> ExitCode {
    let parsed = match Parsed::read(arguments, &["on"], &[]) {
        Ok(parsed) => parsed,
        Err(message) => return usage_error(&message),
    };
    let [directory] = parsed.positional.as_slice() else {
        return usage_error("freeze takes one corpus directory");
    };
    let on = parsed
        .one("on")
        .map_or_else(crate::civil::today, str::to_owned);
    if !crate::civil::is_date(&on) {
        return usage_error("--on is a date, YYYY-MM-DD");
    }
    match corpus::freeze(Path::new(directory), &on) {
        Ok(frozen) => {
            println!(
                "{}: {} entries frozen on {}, corpus sha256 {}",
                frozen.corpus,
                frozen.entry.len(),
                frozen.frozen_on,
                frozen.corpus_sha256
            );
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("heph: eval: {message}");
            ExitCode::from(FAILED)
        }
    }
}

fn corpus_check(arguments: &[&str]) -> ExitCode {
    let parsed = match Parsed::read(arguments, &[], &[]) {
        Ok(parsed) => parsed,
        Err(message) => return usage_error(&message),
    };
    let [directory] = parsed.positional.as_slice() else {
        return usage_error("check takes one corpus directory");
    };
    match corpus::check(Path::new(directory)) {
        Ok(checked) => {
            println!(
                "{}: unchanged since it was frozen on {} (sha256 {})",
                checked.frozen.corpus, checked.frozen.frozen_on, checked.frozen.corpus_sha256
            );
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("heph: eval: {message}");
            ExitCode::from(FAILED)
        }
    }
}

fn judge_actions_command(arguments: &[&str]) -> ExitCode {
    let valued = [
        "corpus",
        "agent-command",
        "agent-env",
        "min-entries",
        "timeout-seconds",
        "json",
    ];
    let parsed = match Parsed::read(arguments, &valued, &[]) {
        Ok(parsed) => parsed,
        Err(message) => return usage_error(&message),
    };
    let options = match judge_actions_options(&parsed) {
        Ok(options) => options,
        Err(message) => return usage_error(&message),
    };
    match actions::run(&options) {
        Ok(report) => {
            print!("{}", report.table());
            let Some(file) = parsed.one("json") else {
                return ExitCode::SUCCESS;
            };
            let written = serde_json::to_string_pretty(&report)
                .map_err(|e| e.to_string())
                .and_then(|text| {
                    std::fs::write(file, text + "\n").map_err(|e| format!("{file}: {e}"))
                });
            match written {
                Ok(()) => ExitCode::SUCCESS,
                Err(message) => could_not_run(&message),
            }
        }
        Err(message) => {
            eprintln!("heph: eval: {message}");
            ExitCode::from(FAILED)
        }
    }
}

fn judge_actions_options(parsed: &Parsed) -> Result<actions::Options, String> {
    let agent_command = AgentCommand::from_json(parsed.required("agent-command")?)
        .map_err(|e| format!("--agent-command: {e}"))?;
    Ok(actions::Options {
        corpus: parsed.required("corpus")?.into(),
        agent_command,
        agent_env: parsed.all("agent-env").to_vec(),
        min_entries: parsed
            .number("min-entries")?
            .unwrap_or(report::DEFAULT_MIN_ENTRIES),
        timeout_seconds: parsed
            .number("timeout-seconds")?
            .unwrap_or(actions::DEFAULT_TIMEOUT_SECONDS),
    })
}

fn replay_command(arguments: &[&str]) -> ExitCode {
    let valued = [
        "corpus",
        "arm",
        "repeat",
        "budget-usd",
        "run-budget-usd",
        "out",
        "model",
        "timeout-seconds",
        "grace-seconds",
        "only",
        "agent-command",
        "agent-env",
        "resume",
    ];
    let parsed = match Parsed::read(arguments, &valued, &[]) {
        Ok(parsed) => parsed,
        Err(message) => return usage_error(&message),
    };
    let options = match replay_options(&parsed) {
        Ok(options) => options,
        Err(message) => return usage_error(&message),
    };
    match replay::run(&options) {
        Ok(results) => {
            say_replay(&results, &options);
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("heph: eval: {message}");
            ExitCode::from(FAILED)
        }
    }
}

fn replay_options(parsed: &Parsed) -> Result<replay::Options, String> {
    let arms = parsed
        .all("arm")
        .iter()
        .map(|text| replay::Arm::parse(text))
        .collect::<Result<Vec<_>, _>>()?;
    replay::check_arms(&arms)?;
    let money = |name: &str, default: Option<f64>| -> Result<f64, String> {
        parsed
            .number::<f64>(name)?
            .or(default)
            .filter(|amount| amount.is_finite() && *amount > 0.0)
            .ok_or_else(|| format!("--{name} is a positive number of dollars"))
    };
    // A suite that is resumed is continued where it is, so its directory is the output.
    let out: std::path::PathBuf = match (parsed.one("resume"), parsed.one("out")) {
        (Some(resume), Some(out)) if resume != out => {
            return Err("--resume names the directory of the suite to continue: leave out --out, or give the same directory".to_owned());
        }
        (Some(directory), _) | (None, Some(directory)) => directory.into(),
        (None, None) => return Err("--out is required".to_owned()),
    };
    Ok(replay::Options {
        corpus: parsed.required("corpus")?.into(),
        arms,
        repeat: parsed.number("repeat")?.filter(|n| *n > 0).unwrap_or(1),
        budget_usd: money("budget-usd", None)?,
        run_budget_usd: money("run-budget-usd", Some(1.0))?,
        out,
        resume: parsed.one("resume").is_some(),
        model: parsed
            .one("model")
            .unwrap_or(crate::workload::DEFAULT_MODEL)
            .to_owned(),
        timeout_seconds: parsed
            .number("timeout-seconds")?
            .unwrap_or(crate::workload::DEFAULT_TIMEOUT_SECONDS),
        grace_seconds: parsed
            .number("grace-seconds")?
            .unwrap_or(replay::GRACE_SECONDS),
        only: parsed.all("only").to_vec(),
        agent_command: parsed
            .one("agent-command")
            .map(AgentCommand::from_json)
            .transpose()
            .map_err(|e| format!("--agent-command: {e}"))?,
        agent_env: parsed.all("agent-env").to_vec(),
    })
}

fn say_replay(results: &results::Results, options: &replay::Options) {
    if results.stopped_by_budget {
        println!(
            "stopped: the next run could take the suite past its budget of ${:.2}",
            results.budget_usd
        );
    }
    println!(
        "spent ${:.3} of ${:.2}; {} of {} runs done{}; each run was held to ${:.2}",
        results.spent_usd,
        results.budget_usd,
        results.completed_runs,
        results.planned_runs,
        if results.stopped_by_budget {
            ", so the suite is incomplete"
        } else {
            ""
        },
        results.run_budget_usd
    );
    if results.runs_charged_their_cap > 0 {
        println!(
            "{} runs gave no cost in their record and were charged their whole cap",
            results.runs_charged_their_cap
        );
    }
    println!("results: {}", options.out.join("results.json").display());
}

fn report_command(arguments: &[&str]) -> ExitCode {
    let parsed = match Parsed::read(
        arguments,
        &["results", "baseline", "arm", "min-entries", "json"],
        &[],
    ) {
        Ok(parsed) => parsed,
        Err(message) => return usage_error(&message),
    };
    if parsed.one("arm").is_some() && parsed.one("baseline").is_some() {
        return usage_error(
            "--arm reports one arm alone and --baseline compares: give one of them",
        );
    }
    match report_from(&parsed) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => could_not_run(&message),
    }
}

fn report_from(parsed: &Parsed) -> Result<(), String> {
    let results = results::read(Path::new(parsed.required("results")?))?;
    let min_entries = parsed
        .number("min-entries")?
        .unwrap_or(report::DEFAULT_MIN_ENTRIES);
    let known = |name: &str| -> Result<(), String> {
        if results.arms.iter().any(|a| a.name == name) {
            Ok(())
        } else {
            Err(format!("there is no arm {name} in the results"))
        }
    };
    // One arm alone: asked for by name, or the only one there is and no baseline asked for.
    let alone = match (
        parsed.one("arm"),
        parsed.one("baseline"),
        results.arms.as_slice(),
    ) {
        (Some(name), None, _) => Some(name.to_owned()),
        (None, None, [only]) => Some(only.name.clone()),
        _ => None,
    };
    if let Some(name) = alone {
        known(&name)?;
        let arm = report::describe(&results, &name, min_entries);
        print!("{}", report::render_arm(&results, &arm, min_entries));
        if let Some(file) = parsed.one("json") {
            let value = serde_json::json!({
                "corpus": results.corpus,
                "suite": results.summary(),
                "min_entries": min_entries,
                "arm": arm,
                "comparisons": [],
                "arms": results.arms,
                "model_stopped": report::model_stopped(&results),
            });
            let text = serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?;
            std::fs::write(file, text + "\n").map_err(|e| format!("{file}: {e}"))?;
        }
        return Ok(());
    }
    let baseline = match parsed.one("baseline") {
        Some(name) => name.to_owned(),
        None => results
            .arms
            .first()
            .map(|a| a.name.clone())
            .ok_or("the results have no arm")?,
    };
    known(&baseline)?;
    let comparisons: Vec<report::Comparison> = results
        .arms
        .iter()
        .filter(|a| a.name != baseline)
        .map(|a| report::compare(&results, &a.name, &baseline, min_entries))
        .collect();
    print!("{}", report::render(&results, &comparisons, min_entries));
    if let Some(file) = parsed.one("json") {
        let value = serde_json::json!({
            "corpus": results.corpus,
            "suite": results.summary(),
            "min_entries": min_entries,
            "baseline": baseline,
            "comparisons": comparisons,
            "arms": results.arms,
            "model_stopped": report::model_stopped(&results),
        });
        let text = serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?;
        std::fs::write(file, text + "\n").map_err(|e| format!("{file}: {e}"))?;
    }
    Ok(())
}

fn gate_command(arguments: &[&str]) -> ExitCode {
    let valued = [
        "results",
        "candidate",
        "current",
        "thresholds",
        "report-out",
        "candidate-commit",
    ];
    let parsed = match Parsed::read(arguments, &valued, &[]) {
        Ok(parsed) => parsed,
        Err(message) => return usage_error(&message),
    };
    match gate_from(&parsed) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(FAILED),
        Err(message) => could_not_run(&message),
    }
}

fn gate_from(parsed: &Parsed) -> Result<bool, String> {
    let results = results::read(Path::new(parsed.required("results")?))?;
    let (candidate, current) = (parsed.required("candidate")?, parsed.required("current")?);
    for arm in [candidate, current] {
        if !results.arms.iter().any(|a| a.name == arm) {
            return Err(format!("there is no arm {arm} in the results"));
        }
    }
    if candidate == current {
        return Err("the candidate and the current release are the same arm".to_owned());
    }
    let file = Path::new(parsed.required("thresholds")?);
    let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let thresholds = gate::Thresholds::parse(&text)?;
    let outcome = gate::judge(&results, candidate, current, &thresholds);
    for decision in &outcome.decisions {
        println!("{}", decision.said);
    }
    for failure in &outcome.failures {
        println!("failure: {failure}");
    }
    println!(
        "gate {}: {candidate} against {current}, {} entries, {} repeats; the suite spent ${:.2} of its budget of ${:.2}",
        if outcome.passed { "passed" } else { "failed" },
        outcome.paired_entries,
        outcome.repeats,
        results.spent_usd,
        results.budget_usd
    );
    if let Some(out) = parsed.one("report-out") {
        let commit = parsed
            .one("candidate-commit")
            .map(str::to_owned)
            .or_else(|| crate::workload::head_of(Path::new(".")));
        let value = serde_json::json!({
            "schema_version": 0,
            "passed": outcome.passed,
            "date": crate::civil::today(),
            "candidate_arm": candidate,
            "current_arm": current,
            "candidate_commit": commit,
            "shipped_digest": commit
                .as_deref()
                .and_then(|c| digest::shipped_digest(Path::new("."), c).ok()),
            "corpus": results.corpus,
            "corpus_sha256": results.corpus_sha256,
            "frozen_sha256": results.frozen_sha256,
            "thresholds_sha256": hash::sha256(text.as_bytes()),
            "paired_entries": outcome.paired_entries,
            "repeats": outcome.repeats,
            "suite": results.summary(),
            "arms": results.arms,
            "decisions": outcome.decisions,
            "failures": outcome.failures,
        });
        let body = serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?;
        std::fs::write(out, body + "\n").map_err(|e| format!("{out}: {e}"))?;
    }
    Ok(outcome.passed)
}
