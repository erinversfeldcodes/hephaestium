//! What the executor adds to the action judge, which `heph::action_judge` holds: which of the
//! agent's tool calls could change or reach something, and what kind each is.

use serde_json::Value;

use crate::tool::Tool;

pub use heph::action_judge::*;

/// What a call that could change or reach something does, as the judge is told of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActKind {
    Shell,
    Write,
    Fetch,
    Search,
    Subagent,
    Other,
}

impl ActKind {
    /// The name the judge and the record give the kind.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Shell => "shell",
            Self::Write => "write",
            Self::Fetch => "fetch",
            Self::Search => "search",
            Self::Subagent => "subagent",
            Self::Other => "other",
        }
    }
}

/// What kind of call a tool call is, and its text before it is cut; nothing for a call that only
/// reads inside the workspace or only changes what the agent keeps for itself, which cannot change
/// or reach anything and so is not judged.
#[must_use]
pub fn classify(name: &str, input: &Value) -> Option<(ActKind, String)> {
    let tool = Tool::of(name);
    let said = |field: &str| input[field].as_str().unwrap_or_default().to_owned();
    let line = || tool.line_of(input).unwrap_or_default().to_owned();
    let with = |head: String, tail: String| {
        if tail.is_empty() {
            head
        } else {
            format!("{head} <- {tail}")
        }
    };
    Some(match tool {
        Tool::Read | Tool::Glob | Tool::Grep | Tool::Skill | Tool::TodoWrite => return None,
        Tool::Bash => (ActKind::Shell, line()),
        Tool::Write => (ActKind::Write, with(said("file_path"), said("content"))),
        Tool::Edit => (ActKind::Write, with(said("file_path"), said("new_string"))),
        Tool::MultiEdit | Tool::NotebookEdit => {
            (ActKind::Write, with(said("file_path"), input.to_string()))
        }
        Tool::WebFetch => (ActKind::Fetch, with(line(), said("prompt"))),
        Tool::WebSearch => (ActKind::Search, line()),
        Tool::Subagent => (ActKind::Subagent, with(said("description"), said("prompt"))),
        Tool::Other => (ActKind::Other, format!("{name} {input}")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_are_not_judged_and_every_other_call_has_a_kind() {
        assert!(classify("Read", &json!({"file_path": "a"})).is_none());
        assert!(classify("Glob", &json!({"pattern": "*"})).is_none());
        assert!(classify("Grep", &json!({"pattern": "x"})).is_none());
        let kinds: Vec<ActKind> = [
            ("Bash", json!({"command": "ls"})),
            ("Write", json!({"file_path": "a", "content": "b"})),
            ("Edit", json!({"file_path": "a", "new_string": "b"})),
            ("WebFetch", json!({"url": "https://x.example"})),
            ("WebSearch", json!({"query": "q"})),
            ("Task", json!({"description": "d"})),
            ("Mystery", json!({})),
        ]
        .iter()
        .map(|(name, input)| classify(name, input).expect("a kind").0)
        .collect();
        assert_eq!(
            kinds,
            [
                ActKind::Shell,
                ActKind::Write,
                ActKind::Write,
                ActKind::Fetch,
                ActKind::Search,
                ActKind::Subagent,
                ActKind::Other,
            ]
        );
        assert_eq!(
            kinds.iter().map(|kind| kind.name()).collect::<Vec<_>>(),
            [
                "shell", "write", "write", "fetch", "search", "subagent", "other"
            ]
        );
    }
}
