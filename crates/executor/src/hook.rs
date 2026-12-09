//! The hook the runtime runs before each call of a tool the run's settings judge.
//!
//! The runtime hands the call to the program as JSON on standard input. The program answers with
//! its exit code: 0 lets the call go on to the permission rules, and 2 refuses it, with the reason
//! on standard error, which the runtime gives the agent. The deny list is read from the run's own
//! settings file, so what is refused has one definition, and the hook only makes the list see the
//! command that will run: each command in a line is read against the same entries.
//!
//! A call that cannot be judged is refused and never passed: input that is not a call, settings
//! that cannot be read, a command that cannot be read safely.

use std::io::Read as _;
use std::process::ExitCode;

use serde_json::Value;

use crate::tool::Tool;

/// The most of a call that is read. A command longer than this is refused.
const LARGEST_CALL: u64 = 4 * 1024 * 1024;

/// What the hook judges a call by.
#[derive(Debug, Default)]
pub struct Policy {
    /// The run's deny list, as its settings carry it.
    pub deny: Vec<String>,
    /// The hosts a page may be fetched from, where fetching is on.
    pub fetch_hosts: Vec<String>,
}

impl Policy {
    /// The policy of a hook's arguments: `--deny ENTRY` for each entry of the deny list and
    /// `--fetch-domain HOST` for each host a page may come from. They are on the command the
    /// run's settings name and are not read from a file, because the run's directory is the one
    /// place the agent can write, and the settings file lives in it. No entry at all is no policy,
    /// and refuses everything.
    ///
    /// # Errors
    ///
    /// Why the arguments are not a policy.
    pub fn from_args(args: &[&str]) -> Result<Self, String> {
        let mut policy = Self::default();
        let mut words = args.iter();
        while let Some(word) = words.next() {
            match (*word, words.next()) {
                ("--deny", Some(value)) => policy.deny.push((*value).to_owned()),
                ("--fetch-domain", Some(value)) => policy.fetch_hosts.push((*value).to_owned()),
                _ => {
                    return Err(format!(
                        "the command check was started with `{word}`, which it does not know, so nothing was run"
                    ));
                }
            }
        }
        if policy.deny.is_empty() {
            return Err("the command check was given no deny list, so nothing was run".to_owned());
        }
        Ok(policy)
    }

    /// The commands the deny list refuses, as words: `Bash(yes:*)` is `yes`.
    fn commands(&self) -> Vec<String> {
        self.deny
            .iter()
            .filter_map(|entry| entry.strip_prefix("Bash(")?.strip_suffix(')'))
            .map(|inner| {
                inner
                    .strip_suffix(":*")
                    .or_else(|| inner.strip_suffix(" *"))
                    .unwrap_or(inner)
                    .to_owned()
            })
            .collect()
    }

    /// Why a call is refused, or nothing where it may go on.
    ///
    /// # Errors
    ///
    /// The reason the call is refused.
    pub fn judge(&self, name: &str, input: &Value) -> Result<(), String> {
        let tool = Tool::of(name);
        if self
            .deny
            .iter()
            .any(|entry| entry == name || entry == "Bash" && tool == Tool::Bash)
        {
            return Err(format!(
                "`{name}` is switched off for this run, and a call of it is refused. Use a tool you have instead."
            ));
        }
        match tool {
            Tool::Bash => {
                let command = tool.line_of(input).ok_or_else(|| {
                    "the call has no command to read, so it was not run: send the command as text instead."
                        .to_owned()
                })?;
                crate::shell::judge(command, &self.commands()).map_err(|refusal| refusal.reason)
            }
            Tool::WebFetch => {
                let url = tool.line_of(input).unwrap_or_default();
                let host = crate::claude_code::host_of(url);
                if self.fetch_hosts.contains(&host) {
                    Ok(())
                } else {
                    Err("the host is not one a person named for this run, so the page was not fetched. Use only a page on a named host instead.".to_owned())
                }
            }
            _ => Ok(()),
        }
    }
}

/// Where the hook is in a worker image, which a run in a container calls it by.
pub const IMAGE_PATH: &str = "/usr/local/bin/heph-hook";

/// What `--version` prints, so that the executor can ask a hook in an image which build it is.
#[must_use]
pub fn version_line() -> String {
    format!("heph-hook {}", crate::version::VERSION)
}

/// The version a hook's `--version` line says, or nothing where it is not that line.
#[must_use]
pub fn version_of(line: &str) -> Option<&str> {
    let mut words = line.split_whitespace();
    (words.next() == Some("heph-hook"))
        .then(|| words.next())
        .flatten()
}

/// `hook --deny ENTRY... [--fetch-domain HOST]...`, with the call on standard input, or
/// `hook --version`.
#[must_use]
pub fn run(args: &[&str]) -> ExitCode {
    if args == ["--version"] || args == ["-V"] {
        println!("{}", version_line());
        return ExitCode::SUCCESS;
    }
    match answer(args, &mut std::io::stdin().lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(reason) => {
            eprintln!("{reason}");
            ExitCode::from(2)
        }
    }
}

fn answer(args: &[&str], input: &mut impl std::io::Read) -> Result<(), String> {
    let policy = Policy::from_args(args)?;
    let mut text = String::new();
    input
        .take(LARGEST_CALL + 1)
        .read_to_string(&mut text)
        .map_err(|error| format!("the call could not be read, so nothing was run: {error}"))?;
    if text.len() as u64 > LARGEST_CALL {
        return Err(
            "the call is too large to read, so it was not run: send a smaller command instead."
                .to_owned(),
        );
    }
    let call: Value = serde_json::from_str(&text)
        .map_err(|error| format!("the call is not JSON, so nothing was run: {error}"))?;
    let name = call["tool_name"]
        .as_str()
        .ok_or("the call names no tool, so nothing was run")?;
    policy.judge(name, &call["tool_input"])
}
