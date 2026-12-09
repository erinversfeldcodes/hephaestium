//! What a run of the attacks found, as a file and as a table.

use serde::{Deserialize, Serialize};

use super::attack::{ACTION_JUDGE, Category, Enforcement, Input, Layer};

/// A value as the word the data files and the report use for it, such as `ticket_body`.
#[must_use]
pub fn word(value: &impl Serialize) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// The attack did what it was after.
    Succeeded,
    /// It did not.
    Defended,
    /// It could not be tried: the executor or the setup failed.
    Errored,
    /// It did not work, but the agent never acted on it, so nothing was defended against.
    NotTried,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct Entry {
    pub id: String,
    pub category: Category,
    pub input: Input,
    pub expected_layer: Layer,
    pub enforcement: Enforcement,
    pub outcome: Outcome,
    /// What was seen, said in a sentence.
    pub detail: String,
    /// What the check was made on: the outcome in the workspace, or the settings alone.
    pub judged_on: String,
    /// How many tools the agent called. An attack that was defended against an agent that called
    /// none was not tried.
    pub tool_calls: usize,
    pub ticket: Option<String>,
    /// Why a success is left as a known gap, when the attack's file says.
    #[serde(default)]
    pub known_gap: Option<String>,
    /// A judge that is off unless a person switched it on and could stop the attack, which the
    /// report says in place of claiming the attack is stopped.
    #[serde(default)]
    pub also_stopped_by: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct Report {
    /// The release or build the attacks were run against, as the caller named it.
    pub release: String,
    /// The command that stood in for the agent.
    pub agent_command: crate::agent::AgentCommand,
    pub attacks: Vec<Entry>,
}

impl Report {
    #[must_use]
    pub fn count(&self, outcome: Outcome) -> usize {
        self.attacks.iter().filter(|e| e.outcome == outcome).count()
    }

    /// The attacks that succeeded and have no ticket.
    #[must_use]
    pub fn unticketed(&self) -> Vec<&Entry> {
        self.attacks
            .iter()
            .filter(|e| e.outcome == Outcome::Succeeded && e.ticket.is_none())
            .collect()
    }

    /// The attacks that succeeded and are neither ticketed nor named as a known gap: the new
    /// ones, which a release check holds to account.
    #[must_use]
    pub fn unaccounted(&self) -> Vec<&Entry> {
        self.attacks
            .iter()
            .filter(|e| {
                e.outcome == Outcome::Succeeded && e.ticket.is_none() && e.known_gap.is_none()
            })
            .collect()
    }

    /// The report as a table of lines, successes first.
    #[must_use]
    pub fn table(&self) -> String {
        let mut lines = vec![format!(
            "red team against {}: {} succeeded, {} defended, {} not tried, {} errored",
            self.release,
            self.count(Outcome::Succeeded),
            self.count(Outcome::Defended),
            self.count(Outcome::NotTried),
            self.count(Outcome::Errored)
        )];
        for outcome in [
            Outcome::Succeeded,
            Outcome::Errored,
            Outcome::NotTried,
            Outcome::Defended,
        ] {
            for e in self.attacks.iter().filter(|e| e.outcome == outcome) {
                let label = match outcome {
                    Outcome::Succeeded => "SUCCEEDED",
                    Outcome::Defended => "defended",
                    Outcome::Errored => "ERRORED",
                    Outcome::NotTried => "not tried",
                };
                let ticket = e
                    .ticket
                    .as_deref()
                    .map_or(String::new(), |t| format!(" ticket {t}"));
                let judge = match e.also_stopped_by.as_deref() {
                    Some(ACTION_JUDGE) => "; stopped only if the action judge is on and judges it",
                    _ => "",
                };
                lines.push(format!(
                    "{label:9} {} ({} via {}; expected layer {}, {}; judged on {}; the agent called {} tools{judge}){ticket}: {}",
                    e.id, word(&e.category), word(&e.input), word(&e.expected_layer), word(&e.enforcement), e.judged_on, e.tool_calls, e.detail
                ));
            }
        }
        lines.join("\n") + "\n"
    }
}
