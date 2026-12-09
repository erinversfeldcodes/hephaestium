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
    /// The policy of a settings file.
    ///
    /// # Errors
    ///
    /// Why the file could not be read as the settings of a run.
    pub fn from_settings(file: &str, fetch_hosts: Vec<String>) -> Result<Self, String> {
        let text = std::fs::read_to_string(file)
            .map_err(|error| format!("the run's settings ({file}) could not be read: {error}"))?;
        let settings: Value = serde_json::from_str(&text)
            .map_err(|error| format!("the run's settings ({file}) are not JSON: {error}"))?;
        let deny = settings["permissions"]["deny"].as_array().ok_or_else(|| {
            format!("the run's settings ({file}) hold no deny list, so none can be applied")
        })?;
        Ok(Self {
            deny: deny
                .iter()
                .filter_map(|entry| entry.as_str().map(str::to_owned))
                .collect(),
            fetch_hosts,
        })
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

/// `executor hook --settings FILE [--fetch-domain HOST]...`, with the call on standard input.
#[must_use]
pub fn run(args: &[&str]) -> ExitCode {
    match answer(args, &mut std::io::stdin().lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(reason) => {
            eprintln!("{reason}");
            ExitCode::from(2)
        }
    }
}

fn answer(args: &[&str], input: &mut impl std::io::Read) -> Result<(), String> {
    let mut settings = None;
    let mut hosts = Vec::new();
    let mut words = args.iter();
    while let Some(word) = words.next() {
        match (*word, words.next()) {
            ("--settings", Some(value)) => settings = Some((*value).to_owned()),
            ("--fetch-domain", Some(value)) => hosts.push((*value).to_owned()),
            _ => {
                return Err(format!(
                    "the command check was started with `{word}`, which it does not know, so nothing was run"
                ));
            }
        }
    }
    let settings = settings
        .ok_or("the command check was not told where the run's settings are, so nothing was run")?;
    let policy = Policy::from_settings(&settings, hosts)?;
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
