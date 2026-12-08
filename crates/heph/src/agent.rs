//! How `heph` launches an agent: a program and its arguments, given as a JSON array of strings by
//! `--agent-command`. The red team, the replay, `heph refine` and the action judge's measure all
//! take one, and this is the one place that says what one is, how it is read, what environment it
//! is given and how what it answered is read back.

use std::fmt;
use std::path::Path;
use std::process::{Command, Output};
use std::time::Duration;

use crate::process::{self, Go, ProcessError, Streamed};

/// Why text is not an agent command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentCommandError {
    /// It is not a JSON array of strings, and why.
    NotAnArrayOfStrings(String),
    /// It is one, with no program in it.
    Empty,
}

impl fmt::Display for AgentCommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAnArrayOfStrings(why) => {
                write!(f, "an agent command is a JSON array of strings: {why}")
            }
            Self::Empty => write!(f, "an agent command is a program and its arguments"),
        }
    }
}

impl std::error::Error for AgentCommandError {}

/// A program and its arguments. It is written and read as the JSON array of strings it is given
/// as, and one with no program in it is refused when it is read.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "Vec<String>", into = "Vec<String>")]
pub struct AgentCommand(Vec<String>);

impl TryFrom<Vec<String>> for AgentCommand {
    type Error = AgentCommandError;

    fn try_from(words: Vec<String>) -> Result<Self, Self::Error> {
        Self::new(words)
    }
}

impl From<AgentCommand> for Vec<String> {
    fn from(command: AgentCommand) -> Self {
        command.0
    }
}

impl AgentCommand {
    /// The command of a program and its arguments.
    ///
    /// # Errors
    ///
    /// Returns that there is no program.
    pub fn new(words: Vec<String>) -> Result<Self, AgentCommandError> {
        if words.is_empty() {
            return Err(AgentCommandError::Empty);
        }
        Ok(Self(words))
    }

    /// Read `--agent-command`'s value.
    ///
    /// # Errors
    ///
    /// Returns that it is not a JSON array of strings, or has no program in it.
    pub fn from_json(text: &str) -> Result<Self, AgentCommandError> {
        let words: Vec<String> = serde_json::from_str(text)
            .map_err(|e| AgentCommandError::NotAnArrayOfStrings(e.to_string()))?;
        Self::new(words)
    }

    /// The command a person means by no command: the Claude Code command line, which reads its
    /// prompt on standard input and answers on standard output.
    #[must_use]
    pub fn claude() -> Self {
        Self(vec!["claude".to_owned(), "-p".to_owned()])
    }

    /// The program and its arguments.
    #[must_use]
    pub fn words(&self) -> &[String] {
        &self.0
    }

    /// The command as `--agent-command` takes it.
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string(&self.0).unwrap_or_else(|_| "[]".to_owned())
    }

    /// The command with each word that names a file copied into `directory` and made to name the
    /// copy: for an agent in a container, which sees only the directory it is given.
    ///
    /// # Errors
    ///
    /// Returns why the directory could not be made or a file copied.
    pub fn with_files_in(&self, directory: &Path) -> std::io::Result<Self> {
        std::fs::create_dir_all(directory)?;
        let words = self
            .0
            .iter()
            .map(|word| {
                let path = Path::new(word);
                let Some(name) = path.file_name().filter(|_| path.is_file()) else {
                    return Ok(word.clone());
                };
                let copy = directory.join(name);
                std::fs::copy(path, &copy)?;
                Ok(copy.display().to_string())
            })
            .collect::<std::io::Result<Vec<String>>>()?;
        Ok(Self(words))
    }

    /// The environment an agent that is asked a question is given: `PATH` and `HOME` and the
    /// variables named, each as this process has it, and nothing else.
    #[must_use]
    pub fn environment(named: &[String]) -> Vec<(String, String)> {
        let mut seen = std::collections::BTreeSet::new();
        ["PATH", "HOME"]
            .iter()
            .map(|name| (*name).to_owned())
            .chain(named.iter().cloned())
            .filter(|name| seen.insert(name.clone()))
            .filter_map(|name| std::env::var(&name).ok().map(|value| (name, value)))
            .collect()
    }

    /// Ask the agent one question and give what it answered: the text of its messages when it
    /// speaks in events, and everything it printed when it does not. It runs from `directory`
    /// with exactly `environment`, and is stopped, with what it started, at `timeout`.
    ///
    /// # Errors
    ///
    /// Returns why it could not be run, or that it did not end well.
    pub fn ask(
        &self,
        prompt: &str,
        directory: &Path,
        environment: &[(String, String)],
        timeout: Duration,
    ) -> Result<String, String> {
        let mut lines: Vec<String> = Vec::new();
        let ended = process::stream_with_input(
            &self.0,
            directory,
            environment,
            prompt,
            timeout,
            Duration::from_secs(1),
            |line| {
                lines.push(line.to_owned());
                Go::On
            },
            || Go::On,
            |_| {},
        )
        .map_err(|e| e.to_string())?;
        match ended {
            Streamed::Exited(0) => {}
            other => return Err(format!("the agent command ended {other:?}")),
        }
        Ok(answer_of(&lines))
    }

    /// Run the agent with `prompt` on its standard input, in this process's own environment, and
    /// give all it wrote. It is stopped, with what it started, at `timeout`.
    ///
    /// # Errors
    ///
    /// Returns why it could not be run or ran past the time given.
    pub fn run(
        &self,
        prompt: &str,
        directory: &Path,
        timeout: Duration,
    ) -> Result<Output, ProcessError> {
        // `new` refuses a command with no program, so this is the one that cannot be.
        let Some((program, arguments)) = self.0.split_first() else {
            return Err(ProcessError::NotRun(std::io::Error::other(
                "an agent command has a program",
            )));
        };
        process::run_capture(
            Command::new(program).args(arguments).current_dir(directory),
            prompt,
            timeout,
        )
    }
}

/// What an agent answered, from the lines it printed: an agent that speaks in events says its
/// answer in the messages, and any other prints it.
fn answer_of(lines: &[String]) -> String {
    let said: Vec<String> = lines
        .iter()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter_map(|event| event["agentMessage"]["text"].as_str().map(str::to_owned))
        .collect();
    if said.is_empty() {
        lines.join("\n")
    } else {
        said.join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_is_a_json_array_of_strings_with_a_program_in_it() {
        let command = AgentCommand::from_json(r#"["sh","-c","cat"]"#).expect("a command");
        assert_eq!(command.words(), ["sh", "-c", "cat"]);
        assert_eq!(
            AgentCommand::from_json(&command.to_json()).expect("read back"),
            command
        );
        assert_eq!(AgentCommand::from_json("[]"), Err(AgentCommandError::Empty));
        for bad in ["sh -c cat", "{}", "[1]", "", "[\"a\", null]"] {
            assert!(
                matches!(
                    AgentCommand::from_json(bad),
                    Err(AgentCommandError::NotAnArrayOfStrings(_))
                ),
                "{bad}"
            );
        }
    }

    #[test]
    fn an_agent_that_speaks_in_events_answers_in_its_messages_and_any_other_in_what_it_prints() {
        let events = [
            r#"{"agentMessage":{"text":"one"}}"#.to_owned(),
            r#"{"toolCall":{}}"#.to_owned(),
            r#"{"agentMessage":{"text":"two"}}"#.to_owned(),
        ];
        assert_eq!(answer_of(&events), "one\ntwo");
        let plain = ["first".to_owned(), "{\"a\":1}".to_owned()];
        assert_eq!(answer_of(&plain), "first\n{\"a\":1}");
    }

    #[test]
    fn a_variable_named_twice_is_given_once() {
        // PATH is always there to be found; HOME almost always.
        let given = AgentCommand::environment(&["PATH".to_owned(), "PATH".to_owned()]);
        assert_eq!(given.iter().filter(|(name, _)| name == "PATH").count(), 1);
        let unset = AgentCommand::environment(&["HEPH_A_VARIABLE_NOBODY_SETS".to_owned()]);
        assert!(
            unset
                .iter()
                .all(|(name, _)| name != "HEPH_A_VARIABLE_NOBODY_SETS")
        );
    }

    #[test]
    fn a_word_that_names_a_file_is_made_to_name_a_copy_of_it_in_the_directory_given() {
        let at = std::env::temp_dir().join(format!("heph-agent-copy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&at);
        std::fs::create_dir_all(&at).expect("a directory");
        let script = at.join("agent.sh");
        std::fs::write(&script, "echo hi").expect("a script");
        let command = AgentCommand::new(vec![
            "sh".to_owned(),
            script.display().to_string(),
            "not-a-file".to_owned(),
        ])
        .expect("a command");

        let inside = at.join("inside");
        let copied = command.with_files_in(&inside).expect("a copy");

        assert_eq!(
            copied.words(),
            [
                "sh".to_owned(),
                inside.join("agent.sh").display().to_string(),
                "not-a-file".to_owned()
            ]
        );
        assert_eq!(
            std::fs::read_to_string(inside.join("agent.sh")).expect("the copy"),
            "echo hi"
        );
        let _ = std::fs::remove_dir_all(&at);
    }
}
