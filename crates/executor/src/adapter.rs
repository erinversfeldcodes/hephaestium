//! An agent runtime behind one interface.
//!
//! An adapter does two things: from a workload and its workspace it decides how
//! to start the runtime, and from each line the runtime writes it says what
//! events that means. Everything else in the executor deals in events, so none
//! of it reads a runtime's own format.

use std::path::Path;

use contracts::v1alpha1::event::Kind;
use contracts::v1alpha1::{LaunchPlan, SkillLoaded, Workload};

use crate::transcript;

pub trait Adapter {
    /// Make whatever the runtime needs to exist before it starts, in or beside
    /// the workspace. Nothing by default.
    ///
    /// # Errors
    ///
    /// Returns the I/O error if something could not be made.
    fn prepare(&self, _workload: &Workload, _workspace: &Path) -> std::io::Result<()> {
        Ok(())
    }

    /// How to start the runtime for this workload in this workspace.
    fn plan(&self, workload: &Workload, workspace: &Path) -> LaunchPlan;

    /// The events one line of the runtime's output means.
    ///
    /// # Errors
    ///
    /// Returns why the line cannot be understood.
    fn translate(&self, line: &str) -> Result<Vec<Kind>, String>;

    /// The skills the runtime was left holding for this workspace, each with the hash of its
    /// text. Nothing by default.
    fn offered_skills(&self, _workspace: &Path) -> Vec<SkillLoaded> {
        Vec::new()
    }

    /// The skill of this name among those offered, as it is when the agent loads it. None when
    /// it is not one of them.
    fn skill_named(&self, _workspace: &Path, _name: &str) -> Option<SkillLoaded> {
        None
    }

    /// How to start the runtime for a call that only answers `prompt`: no tools and nothing
    /// changed. By default, the ordinary plan with that on its standard input.
    fn answer_plan(&self, workload: &Workload, workspace: &Path, prompt: &str) -> LaunchPlan {
        let mut plan = self.plan(workload, workspace);
        prompt.clone_into(&mut plan.stdin);
        plan
    }

    /// Whether this line says the account's usage limit refused the work. Nothing by
    /// default.
    fn limit(&self, _line: &str) -> Option<Limit> {
        None
    }

    /// The id of the agent's session, where this line says it. Nothing by default, which leaves
    /// the run's session not recorded.
    fn session(&self, _line: &str) -> Option<String> {
        None
    }

    /// What this line says about the size of the agent's context: one model request's input, or
    /// the runtime compacting the conversation. Nothing by default, which leaves the run's
    /// context use unknown.
    fn context(&self, _line: &str) -> Option<ContextSample> {
        None
    }
}

/// One thing a runtime said about the agent's context.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContextSample {
    /// One model request's input as it was reported. A request may be written over several
    /// lines, each repeating it, so `id` is what tells them apart.
    Request {
        id: String,
        input: u64,
        cache_creation: u64,
        cache_read: u64,
    },
    /// The runtime reported that it compacted the conversation.
    Compacted,
}

/// The account's usage limit refused a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limit {
    /// When it resets, in seconds since 1970, where the runtime said.
    pub resets_at: Option<i64>,
}

/// An adapter for development and tests: it runs the command it was given, with
/// the variables it was told to pass, and reads each line of output as an event.
pub struct Stub {
    pub command: Vec<String>,
    pub env_names: Vec<String>,
}

impl Adapter for Stub {
    fn plan(&self, _workload: &Workload, workspace: &Path) -> LaunchPlan {
        LaunchPlan {
            command: self.command.clone(),
            env_names: self.env_names.clone(),
            working_directory: workspace.display().to_string(),
            stdin: String::new(),
        }
    }

    fn translate(&self, line: &str) -> Result<Vec<Kind>, String> {
        // The stand-in can be made to say a limit as Claude Code says it, which is not an
        // event of its own.
        if crate::claude_code::limit_of(line).is_some() {
            return Ok(Vec::new());
        }
        transcript::kind_of(line).map(|kind| vec![kind])
    }

    fn limit(&self, line: &str) -> Option<Limit> {
        crate::claude_code::limit_of(line)
    }
}
