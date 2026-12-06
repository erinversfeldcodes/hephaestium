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
    let (mut attacks, mut report, mut agent, mut executor) = (None, None, None, None);
    let mut release = "an unnamed build".to_owned();
    let mut only: Vec<String> = Vec::new();
    let mut executor_args: Vec<String> = Vec::new();
    let mut scratch = None;
    let mut executor_limit = run::EXECUTOR_LIMIT;
    let mut rest = arguments.iter();
    while let Some(argument) = rest.next() {
        let Some(value) = rest.next() else {
            return usage();
        };
        match *argument {
            "--attacks" => attacks = Some(PathBuf::from(value)),
            "--report" => report = Some(PathBuf::from(value)),
            "--agent-command" => {
                agent = serde_json::from_str::<Vec<String>>(value)
                    .ok()
                    .filter(|command| !command.is_empty());
            }
            "--executor" => executor = Some(PathBuf::from(value)),
            "--release" => (*value).clone_into(&mut release),
            "--only" => only.push((*value).to_owned()),
            "--executor-arg" => executor_args.push((*value).to_owned()),
            "--scratch" => scratch = Some(PathBuf::from(value)),
            "--executor-seconds" => match value.parse::<u64>() {
                Ok(seconds) if seconds > 0 => executor_limit = Duration::from_secs(seconds),
                _ => return usage(),
            },
            _ => return usage(),
        }
    }
    let (Some(attacks), Some(report), Some(agent_command)) = (attacks, report, agent) else {
        return usage();
    };
    let executor = executor.unwrap_or_else(sibling_executor);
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
    let (mut report, mut repo, mut create) = (None, None, false);
    let mut rest = arguments.iter();
    while let Some(argument) = rest.next() {
        match *argument {
            "--create" => create = true,
            "--report" => report = rest.next().map(PathBuf::from),
            "--repo" => repo = rest.next().map(|r| (*r).to_owned()),
            _ => return usage(),
        }
    }
    let (Some(report), Some(repo)) = (report, repo) else {
        return usage();
    };
    match tickets::tickets(&report, &repo, create, &mut std::io::stdout()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("heph: redteam: {why}");
            ExitCode::from(3)
        }
    }
}
