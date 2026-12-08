//! Where the time of a run's calls went, worked out from the events the run writes: the time a
//! call took is the time between its event and its result's.

use std::collections::BTreeMap;

use contracts::v1alpha1::event::Kind;
use contracts::v1alpha1::{CallTime, KindTime, RepeatedCommand, TimeSpent};

use crate::redact::Redactor;
use crate::tool::Tool;

/// The longest a command is kept for, so a heredoc does not fill the record.
const COMMAND_CHARACTERS: usize = 300;
/// How many of the longest calls the record lists.
const LONGEST: usize = 3;
/// How many repeated commands the record lists.
const REPEATED: usize = 10;

const TESTS: &str = "tests";
const BUILDS: &str = "builds";
const WAITING: &str = "waiting";
const MODEL: &str = "model";
const EDITING: &str = "reading and editing";
const OTHER: &str = "other";

#[derive(Clone)]
struct Pending {
    name: String,
    command: String,
    began_ms: i64,
}

/// What has been seen of a run's calls so far.
#[derive(Default, Clone)]
pub struct Timing {
    pending: BTreeMap<String, Pending>,
    // The kinds of time, in milliseconds.
    by_kind: BTreeMap<&'static str, u64>,
    done: Vec<(String, String, u64)>,
    commands: BTreeMap<String, u32>,
    // When the last event that is not a heartbeat was seen: the model works between a result
    // and the next thing the agent says or asks.
    last_ms: Option<i64>,
    any_call: bool,
}

impl Timing {
    /// Take one event, made at `ms` since the epoch.
    pub fn observe(&mut self, kind: &Kind, ms: i64) {
        match kind {
            Kind::ToolCall(call) => {
                self.model_until(ms);
                self.any_call = true;
                let command = command_of(call.input.as_ref());
                *self.commands.entry(command.clone()).or_default() += 1;
                self.pending.insert(
                    call.id.clone(),
                    Pending {
                        name: call.name.clone(),
                        command,
                        began_ms: ms,
                    },
                );
            }
            Kind::ToolResult(result) => {
                if let Some(call) = self.pending.remove(&result.call_id) {
                    let spent = u64::try_from(ms - call.began_ms).unwrap_or(0);
                    *self
                        .by_kind
                        .entry(kind_of(&call.name, &call.command))
                        .or_default() += spent;
                    self.done.push((call.name, call.command, spent));
                }
            }
            Kind::AgentMessage(_) => self.model_until(ms),
            // Only what the agent itself makes marks where the model's turn began.
            Kind::Cost(_) => {}
            _ => return,
        }
        self.last_ms = Some(ms);
    }

    fn model_until(&mut self, ms: i64) {
        if self.pending.is_empty()
            && let Some(last) = self.last_ms
        {
            *self.by_kind.entry(MODEL).or_default() += u64::try_from(ms - last).unwrap_or(0);
        }
    }

    /// The step the run is in at `now_ms`, in words: the call that has not returned, or that
    /// none is open.
    #[must_use]
    pub fn step(&self, now_ms: i64, redactor: &Redactor) -> String {
        match self.pending.values().max_by_key(|call| -call.began_ms) {
            Some(call) => format!(
                "{} `{}`, which had run for {}s",
                call.name,
                shorten(&redactor.text(&call.command)),
                (now_ms - call.began_ms).max(0) / 1000
            ),
            None => "no call was open: the model was working or the agent was quiet".to_owned(),
        }
    }

    /// What the record says, at `now_ms`, with the secrets `redactor` holds taken out. Absent
    /// when the agent made no call.
    #[must_use]
    pub fn finish(mut self, now_ms: i64, redactor: &Redactor) -> Option<TimeSpent> {
        if !self.any_call {
            return None;
        }
        // Redacted before it is cut: a secret that straddles the cut would no longer match.
        let kept = |command: &str| shorten(&redactor.text(command));
        let mut unreturned: Vec<CallTime> = self
            .pending
            .values()
            .map(|call| CallTime {
                name: call.name.clone(),
                command: kept(&call.command),
                ms: u64::try_from(now_ms - call.began_ms).unwrap_or(0),
            })
            .collect();
        // A call that never returned still took the time: a run that timed out inside a wait
        // loop shows that waiting.
        for call in self.pending.values() {
            *self
                .by_kind
                .entry(kind_of(&call.name, &call.command))
                .or_default() += u64::try_from(now_ms - call.began_ms).unwrap_or(0);
        }
        unreturned.sort_by_key(|call| std::cmp::Reverse(call.ms));
        self.done.sort_by_key(|call| std::cmp::Reverse(call.2));
        let mut repeated: Vec<RepeatedCommand> = self
            .commands
            .iter()
            .filter(|(command, times)| **times > 2 && !command.is_empty())
            .map(|(command, times)| RepeatedCommand {
                command: kept(command),
                times: *times,
            })
            .collect();
        repeated.sort_by(|a, b| b.times.cmp(&a.times).then(a.command.cmp(&b.command)));
        repeated.truncate(REPEATED);
        Some(TimeSpent {
            by_kind: self
                .by_kind
                .iter()
                .filter(|(_, ms)| **ms > 0)
                .map(|(kind, ms)| KindTime {
                    kind: (*kind).to_owned(),
                    ms: *ms,
                })
                .collect(),
            longest: self
                .done
                .iter()
                .take(LONGEST)
                .map(|(name, command, ms)| CallTime {
                    name: name.clone(),
                    command: kept(command),
                    ms: *ms,
                })
                .collect(),
            unreturned,
            repeated_commands: repeated,
        })
    }
}

fn shorten(command: &str) -> String {
    command.chars().take(COMMAND_CHARACTERS).collect()
}

/// What a call was asked to do: the command, or else the file or the pattern.
fn command_of(input: Option<&pbjson_types::Struct>) -> String {
    let Some(Ok(serde_json::Value::Object(fields))) = input.map(serde_json::to_value) else {
        return String::new();
    };
    ["command", "file_path", "pattern", "path"]
        .iter()
        .find_map(|key| fields.get(*key).and_then(|v| v.as_str()))
        .unwrap_or_default()
        .to_owned()
}

/// The kind of work a call was.
fn kind_of(name: &str, command: &str) -> &'static str {
    if Tool::of(name) != Tool::Bash {
        return EDITING;
    }
    let words = command.to_lowercase();
    let has = |needles: &[&str]| needles.iter().any(|n| words.contains(n));
    // A loop that waits for something is waiting, whatever it also names.
    if has(&["sleep", "pgrep", "tail -f", "watch "])
        || words.trim_start().starts_with("until ")
        || words.trim_start().starts_with("while ")
    {
        WAITING
    } else if has(&[
        "cargo test",
        "cargo nextest",
        "mix test",
        "vitest",
        "pytest",
        "npm test",
        "npm run test",
        "jest",
        "playwright",
        "test-changed",
    ]) {
        TESTS
    } else if has(&[
        "cargo build",
        "cargo check",
        "cargo clippy",
        "mix compile",
        "mix deps",
        "npm install",
        "npm ci",
        "npm run build",
        "make",
        "docker build",
        "tsc",
    ]) {
        BUILDS
    } else {
        OTHER
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use contracts::v1alpha1::{ToolCall, ToolResult};

    const SECRET: &str = "made-up-secret-value-0123456789";

    fn call(id: &str, name: &str, command: &str) -> Kind {
        Kind::ToolCall(ToolCall {
            id: id.to_owned(),
            name: name.to_owned(),
            input: serde_json::from_value(serde_json::json!({ "command": command })).ok(),
        })
    }

    fn result(id: &str) -> Kind {
        Kind::ToolResult(ToolResult {
            call_id: id.to_owned(),
            ..Default::default()
        })
    }

    // A command whose secret begins before the 300th character and ends after it.
    fn straddling() -> String {
        format!("{}{SECRET} tail", "x".repeat(COMMAND_CHARACTERS - 10))
    }

    fn redactor() -> Redactor {
        Redactor::new([("TOKEN", SECRET)])
    }

    fn leaks(text: &str) -> bool {
        // Any run of the secret's first characters that the cut left behind.
        text.contains(&SECRET[..8])
    }

    #[test]
    fn a_secret_straddling_the_cut_leaves_no_part_of_itself_in_the_record() {
        let command = straddling();
        let mut timing = Timing::default();
        timing.observe(&call("a", "Bash", &command), 0);
        timing.observe(&result("a"), 10);
        for (i, _) in (0..3).enumerate() {
            let id = format!("r{i}");
            timing.observe(&call(&id, "Bash", &command), 20);
            timing.observe(&result(&id), 30);
        }
        timing.observe(&call("open", "Bash", &command), 40);
        let redactor = redactor();
        let step = timing.step(50, &redactor);
        let spent = timing.finish(50, &redactor).unwrap();
        assert!(!leaks(&step), "{step}");
        for call in spent.longest.iter().chain(&spent.unreturned) {
            assert!(!leaks(&call.command), "{}", call.command);
        }
        for repeated in &spent.repeated_commands {
            assert!(!leaks(&repeated.command), "{}", repeated.command);
        }
        assert_eq!(
            (
                spent.longest.len(),
                spent.unreturned.len(),
                spent.repeated_commands.len()
            ),
            (LONGEST, 1, 1)
        );
    }

    #[test]
    fn a_call_that_never_returned_adds_its_running_time_to_its_kind() {
        let mut timing = Timing::default();
        timing.observe(&call("a", "Bash", "sleep 1000"), 0);
        let spent = timing.finish(9000, &Redactor::default()).unwrap();
        let waiting = spent.by_kind.iter().find(|k| k.kind == WAITING).unwrap();
        assert_eq!(waiting.ms, 9000);
    }
}
