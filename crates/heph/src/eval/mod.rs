//! `heph eval`: the replay corpus, the replay of it through two harness versions, the paired
//! report of what that showed, and the gate a release has to pass.

pub mod args;
pub mod corpus;
pub mod hash;
pub mod history;
pub mod verify;

use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use args::Parsed;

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
    if !corpus::is_date(before) {
        return Err("--before is a date, YYYY-MM-DD".to_owned());
    }
    let repository = parsed.required("repository")?;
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
        repository,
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
        if !parsed.all("id").is_empty() && !parsed.all("id").contains(&entry.id) {
            continue;
        }
        match verify::one(entry, repo, &scratch, limit)? {
            verify::Result::Verified(note) => {
                verify::record(directory, &entry.id, true, &note)?;
                println!("{}: verified: {note}", entry.id);
            }
            verify::Result::NotVerified(note) => {
                verify::record(
                    directory,
                    &entry.id,
                    false,
                    &format!("not verified: {note}"),
                )?;
                println!("{}: not verified: {note}", entry.id);
                all_good = false;
            }
            verify::Result::NotRun(why) => println!("{}: not run: {why}", entry.id),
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
    let on = parsed.one("on").map_or_else(corpus::today, str::to_owned);
    if !corpus::is_date(&on) {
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
