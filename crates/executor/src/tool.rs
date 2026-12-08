//! The tools of the agent's runtime, as the calls the agent makes name them. One home for the
//! names, so that a tool added or renamed is changed here and nowhere else.

use serde_json::Value;

/// A tool the agent can call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Bash,
    Edit,
    Glob,
    Grep,
    MultiEdit,
    NotebookEdit,
    Read,
    Skill,
    /// The tool that starts another agent. The runtime has named it both ways.
    Subagent,
    TodoWrite,
    WebFetch,
    WebSearch,
    Write,
    /// A tool this executor has no rule for.
    Other,
}

/// Each name a call may have, and the tool it is. A tool with more than one name is listed once
/// for each, the one the runtime now uses first.
const NAMED: [(&str, Tool); 14] = [
    ("Bash", Tool::Bash),
    ("Edit", Tool::Edit),
    ("Glob", Tool::Glob),
    ("Grep", Tool::Grep),
    ("MultiEdit", Tool::MultiEdit),
    ("NotebookEdit", Tool::NotebookEdit),
    ("Read", Tool::Read),
    ("Skill", Tool::Skill),
    ("Task", Tool::Subagent),
    ("Agent", Tool::Subagent),
    ("TodoWrite", Tool::TodoWrite),
    ("WebFetch", Tool::WebFetch),
    ("WebSearch", Tool::WebSearch),
    ("Write", Tool::Write),
];

impl Tool {
    /// The tool a call's name says.
    #[must_use]
    pub fn of(name: &str) -> Self {
        NAMED
            .iter()
            .find(|(named, _)| *named == name)
            .map_or(Self::Other, |(_, tool)| *tool)
    }

    /// Every name the tool is called by, which is none for one the executor has no rule for.
    pub fn names(self) -> impl Iterator<Item = &'static str> {
        NAMED
            .iter()
            .filter(move |(_, tool)| *tool == self)
            .map(|(name, _)| *name)
    }

    /// The name the runtime gives the tool in the lists of what it may use, which is empty for one
    /// the executor has no rule for.
    #[must_use]
    pub fn name(self) -> &'static str {
        self.names().next().unwrap_or_default()
    }

    /// What a call of the tool does, for the tools whose call is one line: the command it runs,
    /// the page it fetches, the search it makes. Nothing for another tool, or an input that does
    /// not say.
    #[must_use]
    pub fn line_of(self, input: &Value) -> Option<&str> {
        let field = match self {
            Self::Bash => "command",
            Self::WebFetch => "url",
            Self::WebSearch => "query",
            _ => return None,
        };
        input[field].as_str()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::Tool;

    #[test]
    fn a_tool_is_known_by_each_name_it_has_and_a_name_it_has_not_is_another() {
        assert_eq!(Tool::of("Bash"), Tool::Bash);
        assert_eq!(Tool::of("Task"), Tool::Subagent);
        assert_eq!(Tool::of("Agent"), Tool::Subagent);
        assert_eq!(Tool::of("bash"), Tool::Other);
        assert_eq!(Tool::of("Mystery"), Tool::Other);
        assert_eq!(
            Tool::Subagent.names().collect::<Vec<_>>(),
            ["Task", "Agent"]
        );
        assert_eq!(Tool::WebSearch.name(), "WebSearch");
        assert_eq!(Tool::Other.name(), "");
    }

    #[test]
    fn the_one_line_calls_say_which_field_holds_the_line() {
        let input = json!({"command": "ls", "url": "https://a.example", "query": "q", "path": "p"});
        assert_eq!(Tool::Bash.line_of(&input), Some("ls"));
        assert_eq!(Tool::WebFetch.line_of(&input), Some("https://a.example"));
        assert_eq!(Tool::WebSearch.line_of(&input), Some("q"));
        assert_eq!(Tool::Write.line_of(&input), None);
        assert_eq!(Tool::Bash.line_of(&json!({})), None);
    }
}
