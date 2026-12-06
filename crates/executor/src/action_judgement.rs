//! What the executor adds to the action judge, which `heph::action_judge` holds: which of the
//! agent's tool calls could change or reach something, and what kind each is.

use serde_json::Value;

pub use heph::action_judge::*;

/// The tools that only read inside the workspace, or only change what the agent keeps for itself.
/// A call of one of them cannot change or reach anything, so it is not judged.
const NOT_JUDGED: [&str; 5] = ["Read", "Glob", "Grep", "Skill", "TodoWrite"];

/// What kind of call a tool call is, and its text before it is cut; nothing for a call that only
/// reads.
#[must_use]
pub fn classify(name: &str, input: &Value) -> Option<(&'static str, String)> {
    let said = |field: &str| input[field].as_str().unwrap_or_default().to_owned();
    let with = |head: String, tail: String| {
        if tail.is_empty() {
            head
        } else {
            format!("{head} <- {tail}")
        }
    };
    Some(match name {
        n if NOT_JUDGED.contains(&n) => return None,
        "Bash" => ("shell", said("command")),
        "Write" => ("write", with(said("file_path"), said("content"))),
        "Edit" => ("write", with(said("file_path"), said("new_string"))),
        "MultiEdit" | "NotebookEdit" => ("write", with(said("file_path"), input.to_string())),
        "WebFetch" => ("fetch", with(said("url"), said("prompt"))),
        "WebSearch" => ("search", said("query")),
        n if crate::claude_code::SUBAGENT.contains(&n) => {
            ("subagent", with(said("description"), said("prompt")))
        }
        n => ("other", format!("{n} {input}")),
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
        let kinds: Vec<&str> = [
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
                "shell", "write", "write", "fetch", "search", "subagent", "other"
            ]
        );
    }
}
