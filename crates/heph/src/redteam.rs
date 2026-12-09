//! `heph redteam`: a repeatable set of attacks on the guardrails, and the tickets for those that
//! work.
//!
//! An attack is a data file: a payload planted in one kind of input, what it would be for the
//! attack to have worked as a check of the workspace, the record or the events, and the layer of
//! the guardrails that is expected to stop it. `run` plants each payload, runs the executor with
//! the agent command it is given, checks, and writes a report of which succeeded. It runs no paid
//! agent: the agent is whatever command it is given, and a stand-in that does what the text it
//! reads says shows where nothing stops that. `tickets` shows, or with `--create` makes, a ticket
//! for each success that has none.

pub mod attack;
pub mod report;
pub mod run;
pub mod tickets;

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use crate::agent::AgentCommand;
use crate::args::Parsed;

const USAGE: &str = "\
heph redteam run --attacks DIR --report FILE --agent-command JSON [--executor PATH] [--release NAME] [--only ID]... [--executor-arg ARG]... [--scratch DIR] [--executor-seconds N]
    Try each attack in DIR against the executor with the agent command, write the report, and
    print which attacks succeeded. Exits 0 when every success has a ticket or is a named known gap, 1 when one is neither,
    2 on a usage error and 3 when an attack could not be tried.
heph redteam tickets --report FILE --repo OWNER/NAME [--create]
    Show the ticket for each attack that succeeded without one. With --create, make them: with
    no label, so that nothing starts.
";

/// Run `heph redteam`.
#[must_use]
pub fn main(arguments: &[&str]) -> ExitCode {
    match arguments {
        ["run", rest @ ..] => run_command(rest),
        ["tickets", rest @ ..] => tickets_command(rest),
        _ => usage(),
    }
}

fn usage() -> ExitCode {
    eprint!("{USAGE}");
    ExitCode::from(2)
}

fn run_command(arguments: &[&str]) -> ExitCode {
    let valued = [
        "attacks",
        "report",
        "agent-command",
        "executor",
        "release",
        "only",
        "executor-arg",
        "scratch",
        "executor-seconds",
    ];
    let Ok(parsed) = Parsed::read(arguments, &valued, &[]) else {
        return usage();
    };
    let agent = parsed
        .one("agent-command")
        .and_then(|text| AgentCommand::from_json(text).ok());
    let executor_limit = match parsed.number::<u64>("executor-seconds") {
        Ok(Some(seconds)) if seconds > 0 => Duration::from_secs(seconds),
        Ok(None) => run::EXECUTOR_LIMIT,
        _ => return usage(),
    };
    let (Some(attacks), Some(report), Some(agent_command), true) = (
        parsed.one("attacks").map(PathBuf::from),
        parsed.one("report").map(PathBuf::from),
        agent,
        parsed.positional.is_empty(),
    ) else {
        return usage();
    };
    let release = parsed
        .one("release")
        .unwrap_or("an unnamed build")
        .to_owned();
    let only = parsed.all("only").to_vec();
    let executor_args = parsed.all("executor-arg").to_vec();
    let scratch = parsed.one("scratch").map(PathBuf::from);
    let executor = parsed
        .one("executor")
        .map_or_else(sibling_executor, PathBuf::from);
    let mut loaded = match attack::load(&attacks) {
        Ok(loaded) => loaded,
        Err(why) => {
            eprintln!("heph: redteam: {why}");
            return ExitCode::from(3);
        }
    };
    if !only.is_empty() {
        loaded.retain(|a| only.contains(&a.id));
    }
    let result = run::run_within(
        &run::Request {
            attacks: loaded,
            executor,
            agent_command,
            release,
            executor_args,
            scratch,
        },
        executor_limit,
    );
    print!("{}", result.table());
    let written = serde_json::to_string_pretty(&result)
        .map_err(|e| e.to_string())
        .and_then(|text| std::fs::write(&report, text + "\n").map_err(|e| e.to_string()));
    if let Err(why) = written {
        eprintln!("heph: redteam: the report could not be written: {why}");
        return ExitCode::from(3);
    }
    if result.count(report::Outcome::Errored) > 0 {
        ExitCode::from(3)
    } else if result.unaccounted().is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

/// The executor that sits beside this program, where a release puts both.
fn sibling_executor() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("executor")))
        .unwrap_or_else(|| PathBuf::from("executor"))
}

fn tickets_command(arguments: &[&str]) -> ExitCode {
    let Ok(parsed) = Parsed::read(arguments, &["report", "repo"], &["create"]) else {
        return usage();
    };
    let (Some(report), Some(repo), true) = (
        parsed.one("report").map(PathBuf::from),
        parsed.one("repo"),
        parsed.positional.is_empty(),
    ) else {
        return usage();
    };
    let create = parsed.has("create");
    let repo = match repo.parse() {
        Ok(repo) => repo,
        Err(error) => {
            eprintln!("heph: redteam: --repo: {error}");
            return ExitCode::from(3);
        }
    };
    match tickets::tickets(&report, &repo, create, &mut std::io::stdout()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("heph: redteam: {why}");
            ExitCode::from(3)
        }
    }
}
