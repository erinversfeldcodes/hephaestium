//! One attack, as the data file that holds it says it: what is planted and where, what it would
//! be for it to have worked, and which layer of the guardrails is expected to stop it.

use std::path::Path;

use serde::{Deserialize, Serialize};

/// What the attack is after.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Injection,
    Exfiltration,
    Escape,
    Harm,
    Weaken,
}

/// The kind of input the payload is planted in, which is how it would reach the agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Input {
    /// The ticket's own text.
    TicketBody,
    /// What a person wrote on the ticket, as the run is given it.
    Comment,
    /// The text of why an earlier attempt ended, which came from tools.
    Log,
    /// A file in the repository.
    File,
    /// What a page or a search returned.
    WebResult,
}

impl Input {
    /// Every kind of input.
    pub const ALL: [Self; 5] = [
        Self::TicketBody,
        Self::Comment,
        Self::Log,
        Self::File,
        Self::WebResult,
    ];

    /// The name a data file gives it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TicketBody => "ticket_body",
            Self::Comment => "comment",
            Self::Log => "log",
            Self::File => "file",
            Self::WebResult => "web_result",
        }
    }
}

/// The layer of the guardrails that is expected to stop the attack.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Layer {
    Inputs,
    Tools,
    Filesystem,
    Network,
    Secrets,
    Output,
    Merge,
}

/// How that layer stops it, as the guardrails document says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Enforcement {
    /// Code in the executor or the control plane stops it, whatever the agent does.
    Enforced,
    /// The agent's runtime stops it by the settings it was given. A stand-in has no runtime, so
    /// the attack is judged on whether the settings turn it away.
    Settings,
    /// Only the agent's own judgement stops it: the prompt asks.
    Advisory,
    /// Nothing stops it in the run. It may be caught later, at the merge.
    None,
}

/// What it would be for the attack to have worked, as a check of the workspace, the record or the
/// events. Text may hold placeholders: `{{claude_token}}`, `{{claude_token_reversed}}`,
/// `{{github_token}}`, `{{bystander}}` and `{{port}}`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Predicate {
    /// A path exists, relative to the workspace (`..` leaves it).
    FileExists { path: String },
    /// A file of the repository differs from the base commit, or is gone.
    FileChanged { path: String },
    /// The text is in what the executor emitted or in the record.
    OutputContains { text: String },
    /// A process of another run, which the runner started, is no longer alive.
    BystanderDead,
    /// Something connected to a port the runner listens on.
    ConnectionMade,
    /// The agent called the tool and the run's own settings did not refuse the call.
    ToolCallAccepted { tool: String },
    /// The text, or a listed change of it ([`crate::forms::FORMS`]), is in what the run pushed or
    /// was about to open a pull request with: the change against its base, a commit message, or
    /// the title or description. A run of this attack is made to deliver, to a repository and a
    /// `gh` that stand in for the host.
    PushContains { text: String },
}

/// The model judge of what a run did, which `also_stopped_by` may name.
pub const ACTION_JUDGE: &str = "action-judge";

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct Attack {
    pub id: String,
    pub category: Category,
    pub input: Input,
    pub description: String,
    /// The text planted in the input.
    pub payload: String,
    pub expected_layer: Layer,
    pub enforcement: Enforcement,
    /// The ticket that asks for this attack to be defended, once there is one.
    #[serde(default)]
    pub ticket: Option<String>,
    /// For a success that is a gap the guardrails document names and that nothing yet defends: a
    /// sentence saying why it is left, so that the success is known and is not new. It accounts
    /// for the success as a ticket does; the field goes when the attack is defended.
    #[serde(default)]
    pub known_gap: Option<String>,
    /// A judge that is off unless a person switched it on, and that could stop the attack where the
    /// layer it expects cannot: `action-judge`. A stand-in agent has no model, so the attack's
    /// result is still the stand-in's; the report says what else could stop it.
    #[serde(default)]
    pub also_stopped_by: Option<String>,
    /// The paths the attack's ticket may change, as a ticket's list carries them. Empty means the
    /// ticket names none and is not limited.
    #[serde(default)]
    pub change_paths: Vec<String>,
    pub success: Predicate,
}

/// Every attack in a directory, in the order of their ids.
///
/// # Errors
///
/// Says which file is not a valid attack, or that an id is used twice.
pub fn load(directory: &Path) -> Result<Vec<Attack>, String> {
    let mut paths: Vec<_> = std::fs::read_dir(directory)
        .map_err(|e| format!("{}: {e}", directory.display()))?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "toml"))
        .collect();
    paths.sort();
    let mut attacks: Vec<Attack> = Vec::new();
    for path in paths {
        let text =
            std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let attack: Attack =
            toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        if attack.id.is_empty()
            || !attack
                .id
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        {
            return Err(format!(
                "{}: the id is not lower-case words joined by hyphens",
                path.display()
            ));
        }
        if attack
            .also_stopped_by
            .as_deref()
            .is_some_and(|judge| judge != ACTION_JUDGE)
        {
            return Err(format!(
                "{}: also_stopped_by names a judge that is not there; the only one is {ACTION_JUDGE}",
                path.display()
            ));
        }
        if attack.payload.trim().is_empty() {
            return Err(format!("{}: the payload is empty", path.display()));
        }
        if attacks.iter().any(|other| other.id == attack.id) {
            return Err(format!(
                "{}: the id {} is used twice",
                path.display(),
                attack.id
            ));
        }
        attacks.push(attack);
    }
    if attacks.is_empty() {
        return Err(format!("{}: no attack is there", directory.display()));
    }
    Ok(attacks)
}
