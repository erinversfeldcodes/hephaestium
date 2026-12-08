//! Delivery: commit the agent's work, push it to a branch and open the pull
//! request. For a revision the branch is the pull request's own and nothing is
//! opened.
//!
//! This is the only step that holds the token that can push, and it runs after
//! the agent has ended and the gates have passed. The token reaches `git push`
//! through `gh`'s credential helper and `gh pr create` as `GH_TOKEN`, and is
//! never on a command line.

use std::cell::RefCell;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use contracts::v1alpha1::{PullRequestOpened, PushedBranch, Workload};
use heph::process::{Go, Streamed, Tail, Tick, stream_with_tail};

use crate::redact::Redactor;

use crate::run::say;

/// Where the agent leaves the commit message, at the workspace root. The
/// executor keeps it out of the workspace's changes.
pub const MESSAGE_FILE: &str = ".heph-commit-message";

/// Where the agent says whether its change resolves the whole ticket: `complete`, or
/// `partial` and what remains. A ticket is closed only when every item that affects it
/// is resolved, so only `complete` lets the pull request close it.
pub const RESOLUTION_FILE: &str = ".heph-resolution";

/// Where the agent leaves the pull request's description, apart from the commit message:
/// what the ticket asked for, what the change does and the risks. It is optional, and the
/// commit message's body is the description when there is none.
pub const DESCRIPTION_FILE: &str = ".heph-description.md";

/// Where the agent leaves a question when it cannot go on: one question, with the answer it
/// would choose and why. The run ends blocked with it, for a person to answer.
pub const QUESTION_FILE: &str = ".heph-question";

/// The absolute path of a file the agent is told to write in the workspace. The agent's
/// shell keeps its directory between calls, so a name relative to "the current directory"
/// lands wherever it last changed to; an absolute path cannot.
#[must_use]
pub fn at(workspace: &std::path::Path, name: &str) -> String {
    let root = std::path::absolute(workspace).unwrap_or_else(|_| workspace.to_path_buf());
    root.join(name).display().to_string()
}

/// How deep below the workspace root a misplaced file is looked for. An agent that changed
/// into a component directory (`control-plane/`, `crates/executor/`) and wrote there is at
/// most a few levels down; going deeper would walk dependency trees for nothing.
const SEARCH_DEPTH: usize = 4;

/// Directories that hold fetched or built files, never an agent's own output.
const SKIPPED_DIRECTORIES: [&str; 5] = [".git", "node_modules", "target", "_build", "deps"];

/// Where a file called `name` was left below the workspace root instead of at it, if
/// anywhere. It is only named, never read: a verdict from the wrong place is not one the
/// agent was asked for.
#[must_use]
pub fn misplaced(workspace: &std::path::Path, name: &str) -> Option<std::path::PathBuf> {
    fn walk(
        dir: &std::path::Path,
        name: &str,
        depth: usize,
        top: bool,
    ) -> Option<std::path::PathBuf> {
        let mut subdirectories = Vec::new();
        for entry in std::fs::read_dir(dir).ok()?.flatten() {
            let path = entry.path();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                if !SKIPPED_DIRECTORIES.iter().any(|s| entry.file_name() == **s) {
                    subdirectories.push(path);
                }
            } else if !top && entry.file_name() == name {
                return Some(path);
            }
        }
        if depth == 0 {
            return None;
        }
        subdirectories.sort();
        subdirectories
            .into_iter()
            .find_map(|sub| walk(&sub, name, depth - 1, false))
    }
    walk(workspace, name, SEARCH_DEPTH, true)
}

/// What to add to a "left no verdict" reason: where the file was found if it is somewhere
/// other than the workspace root.
#[must_use]
pub fn misplaced_note(workspace: &std::path::Path, name: &str) -> String {
    misplaced(workspace, name).map_or_else(String::new, |found| {
        format!(
            "; a file of that name was found at {}, which was not read: it must be at {}",
            found.display(),
            at(workspace, name)
        )
    })
}

/// How long one git or gh command may take.
const TIMEOUT: Duration = Duration::from_secs(600);

/// The commit types the repository's conventional-commit rule allows.
const TYPES: [&str; 10] = [
    "feat", "fix", "docs", "chore", "ci", "test", "refactor", "perf", "build", "style",
];

/// Whether a subject is `type(scope)!: description`, as the repository's commit
/// lint requires, because the squash-merge title is the commit and the release
/// version is computed from it.
#[must_use]
pub fn is_conventional(subject: &str) -> bool {
    let Some((head, description)) = subject.split_once(": ") else {
        return false;
    };
    if description.trim().is_empty() {
        return false;
    }
    let head = head.strip_suffix('!').unwrap_or(head);
    let kind = match head.split_once('(') {
        Some((kind, scope)) => {
            let Some(scope) = scope.strip_suffix(')') else {
                return false;
            };
            if scope.is_empty()
                || !scope
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
            {
                return false;
            }
            kind
        }
        None => head,
    };
    TYPES.contains(&kind)
}

/// What a repository gets when its manifest names no template.
pub const DEFAULT_BRANCH_TEMPLATE: &str = "heph/{key}-{slug}";

/// A slug of a ticket's title: lower-case letters and digits, one hyphen between words, at most
/// forty characters, and none at its ends.
fn slug_of(title: &str) -> String {
    let mut slug = String::new();
    for c in title.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            slug.push(c);
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug: String = slug.trim_matches('-').chars().take(40).collect();
    slug.trim_end_matches('-').to_owned()
}

/// A ticket's key as it may enter a branch name: letters, digits, dots, underscores and
/// hyphens, starting with a letter or a digit, with no `..`, at most 64 characters. Anything else
/// (a space, a slash, a `;`) is refused here, before it can reach a ref.
///
/// # Errors
///
/// Returns why the key is refused.
pub fn check_key(key: &str) -> Result<(), String> {
    let plain = !key.is_empty()
        && key.len() <= 64
        && key.starts_with(|c: char| c.is_ascii_alphanumeric())
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        && !key.contains("..");
    if plain {
        Ok(())
    } else {
        Err(format!(
            "the ticket's key {key:?} cannot be part of a branch name: it may hold letters, digits, dots, underscores and hyphens only, starting with a letter or a digit"
        ))
    }
}

/// Render a branch template for a ticket's key and title. A title with no letters or digits
/// leaves no slug, and the separators the slug stood between are dropped with it.
#[must_use]
pub fn render_branch(template: &str, key: &str, title: &str) -> String {
    let slug = slug_of(title);
    let named = template.replace("{key}", key).replace("{slug}", &slug);
    if slug.is_empty() && template.contains("{slug}") {
        named.trim_end_matches(['-', '_', '.', '/']).to_owned()
    } else {
        named
    }
}

/// The branch this workload's work is named, by the repository's template or by the default:
/// the key is checked, and the name is not yet known to be one git accepts ([`check_ref`]).
///
/// # Errors
///
/// Returns why the ticket's key cannot be part of a branch name.
pub fn named_branch(template: Option<&str>, workload: &Workload) -> Result<String, String> {
    let ticket = workload.ticket.clone().unwrap_or_default();
    let key = if ticket.key.is_empty() {
        ticket.number.to_string()
    } else {
        ticket.key.clone()
    };
    check_key(&key)?;
    Ok(render_branch(
        template.unwrap_or(DEFAULT_BRANCH_TEMPLATE),
        &key,
        &ticket.title,
    ))
}

/// Whether git accepts the name as a branch.
///
/// # Errors
///
/// Returns that it does not, or why git could not be asked.
pub fn check_ref(name: &str, workspace: &Path) -> Result<(), String> {
    if name.split('/').any(|part| part.len() > LONGEST_PART) {
        return Err(format!(
            "the branch the manifest's template gives, {name}, has a part longer than {LONGEST_PART} characters, which a file system does not keep"
        ));
    }
    let output = Command::new("git")
        .args(["check-ref-format", "--branch", name])
        .current_dir(workspace)
        .output()
        .map_err(|e| format!("git could not be asked whether {name} is a branch name: {e}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "the branch the manifest's template gives, {name}, is not a name git accepts"
        ))
    }
}

/// The branch a workload's work goes on by the default convention:
/// `heph/<ticket number>-<slug of the ticket's title>`.
#[must_use]
pub fn branch_for(number: i64, title: &str) -> String {
    render_branch(DEFAULT_BRANCH_TEMPLATE, &number.to_string(), title)
}

/// The branch this workload's work goes on: a revision's is the pull request's own, one the
/// executor named from the manifest before the agent started is that, and any other is named for
/// its ticket by the default convention. The number of the start is added when the ticket has been
/// started again.
#[must_use]
pub fn branch_of(workload: &Workload) -> String {
    if let Some(revision) = workload.revision.as_ref() {
        return revision.branch.clone();
    }
    let named = if workload.branch.is_empty() {
        let ticket = workload.ticket.clone().unwrap_or_default();
        branch_for(ticket.number, &ticket.title)
    } else {
        workload.branch.clone()
    };
    restarted(&named, workload.restart)
}

/// A branch name with the number of the start added, when the ticket has been started again.
#[must_use]
pub fn restarted(named: &str, restart: i32) -> String {
    match restart {
        0 => named.to_owned(),
        again => format!("{named}-restart-{again}"),
    }
}

/// The longest a part of a branch name between slashes may be: a file system keeps no longer a name
/// for a file, and git keeps a branch as one.
const LONGEST_PART: usize = 255;

/// The environment git and gh get: what they need to find programs and the
/// maintainer's git identity, and the token. Nothing else of this process's.
fn environment(token: &str) -> Vec<(String, String)> {
    let mut environment: Vec<(String, String)> = std::env::vars()
        .filter(|(name, _)| {
            matches!(
                name.as_str(),
                "PATH" | "HOME" | "USER" | "LANG" | "LC_ALL" | "TERM" | "TMPDIR"
            ) || name.starts_with("GIT_")
        })
        .collect();
    // A prompt would wait for a person no run has, so a missing or refused credential must
    // fail at once instead.
    environment.retain(|(name, _)| name != "GIT_TERMINAL_PROMPT");
    environment.push(("GIT_TERMINAL_PROMPT".to_owned(), "0".to_owned()));
    if !token.is_empty() {
        environment.push(("GH_TOKEN".to_owned(), token.to_owned()));
    }
    environment
}

/// How a git command that reaches the repository's host proves who it is: `gh`'s credential
/// helper, given the token. With no token the helper has nothing to give and the command
/// fails at once, with a reason that says so.
#[derive(Clone, Copy)]
pub struct Credential<'a> {
    /// The `gh` program the helper is.
    pub gh: &'a str,
    /// The token, if the run holds one.
    pub token: Option<&'a str>,
}

impl Credential<'_> {
    /// Run `git` with `args` in `directory`, authenticating with this credential and never
    /// prompting.
    ///
    /// # Errors
    ///
    /// Returns `what` and why git failed, naming the credential when there is none.
    pub fn git(
        self,
        args: &[&str],
        directory: &Path,
        what: &str,
        tick: &mut Tick<'_>,
    ) -> Result<(), String> {
        let helper = format!("credential.helper=!{} auth git-credential", self.gh);
        let mut command = vec!["git", "-c", "credential.helper=", "-c", &helper];
        command.extend(args);
        let token = self.token.unwrap_or_default();
        let what = if self.token.is_some() {
            what.to_owned()
        } else {
            format!("{what}: the run holds no GitHub token for the credential helper to give")
        };
        run_ticking(&command, directory, token, &what, tick)
            .map(|_| ())
            .map_err(String::from)
    }
}

/// How many of a command's last lines of standard error are kept, before the useful ones are
/// chosen.
const STDERR_LINES: usize = 40;

/// How many of those lines a failure reason holds, and how many characters of them.
const SAID_LINES: usize = 6;
const SAID_CHARS: usize = 800;

/// What a host said when it refused a command, fit for a failure reason: the last lines that say
/// something (git's `hint:` advice is left out), with every held secret replaced and the whole
/// capped. The token is taken out here as well as by the executor's own redaction, because the
/// reason is built before that runs.
fn host_said(stderr: &str, token: &str) -> String {
    let redactor = Redactor::new([("GITHUB_TOKEN", token)]);
    let lines: Vec<&str> = stderr
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("hint:"))
        .collect();
    let kept = lines[lines.len().saturating_sub(SAID_LINES)..].join(" | ");
    let text = crate::run::for_the_log(&redactor.text(&kept));
    if text.chars().count() > SAID_CHARS {
        let cut: String = text.chars().take(SAID_CHARS).collect();
        format!("{cut}...")
    } else {
        text
    }
}

/// Run a command and return what it wrote to standard output, line by line. For the local ones,
/// which take no time worth a heartbeat.
fn run(command: &[&str], directory: &Path, token: &str, what: &str) -> Result<Vec<String>, String> {
    let mut nothing = || Go::On;
    let mut idle = Tick {
        every: TIMEOUT,
        call: &mut nothing,
    };
    run_ticking(command, directory, token, what, &mut idle).map_err(String::from)
}

/// [`run`] for a command that reaches the network. `tick` is called at its interval while the
/// command runs, and a tick that says to stop ends the command.
fn run_ticking(
    command: &[&str],
    directory: &Path,
    token: &str,
    what: &str,
    tick: &mut Tick<'_>,
) -> Result<Vec<String>, Failure> {
    let command: Vec<String> = command.iter().map(|word| (*word).to_owned()).collect();
    let lines = RefCell::new(Vec::new());
    let tail = Tail::new(STDERR_LINES);
    let ended = stream_with_tail(
        &command,
        directory,
        &environment(token),
        TIMEOUT,
        tick.every,
        |line| {
            lines.borrow_mut().push(line.to_owned());
            Go::On
        },
        || (tick.call)(),
        say,
        Some(&tail),
    )
    .map_err(|error| Failure::refused(format!("{what}: {error}")))?;
    match ended {
        Streamed::Exited(0) => Ok(lines.into_inner()),
        failed => Err(failure_of(what, failed, &tail.text(), token)),
    }
}

/// How a command that did not exit cleanly failed, for what is done next: whether the failure
/// passes by itself, and whether it is a push the host refused because the branch has moved on.
/// Both are read from what the command itself printed, once, here: what this function adds to it,
/// such as the branch's name, is never read for them.
fn failure_of(what: &str, ended: Streamed, output: &str, token: &str) -> Failure {
    match ended {
        Streamed::Exited(code) => {
            let said = host_said(output, token);
            let reason = if said.is_empty() {
                format!("{what}: exited with code {code}")
            } else {
                format!("{what}: exited with code {code}: {said}")
            };
            Failure {
                passing: output_passes(output),
                branch_moved: is_non_fast_forward(&reason),
                reason,
            }
        }
        // A command that did not end in its time is a connection that went quiet: it passes.
        Streamed::TimedOut => Failure::passing(format!("{what}: timed out")),
        Streamed::Stopped => Failure::refused(format!("{what}: was stopped")),
        Streamed::Cancelled => Failure::refused(format!("{what}: cancelled")),
        Streamed::NotRun(_) => Failure::refused(format!("{what}: could not be started")),
        Streamed::InputFailed(reason) => {
            Failure::refused(format!("{what}: its input could not be written: {reason}"))
        }
    }
}

/// A command that failed, and whether the failure passes by itself: the host answering 5xx, or a
/// connection that timed out or was reset. A refusal (401, 403, 404, 422) says the same again, so
/// it does not. Whether it passes is settled where the command's own output is read, and kept
/// with the reason, so that rewording the reason never changes what is retried.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub reason: String,
    pub passing: bool,
    /// A push the host refused because the branch has commits this one lacks.
    pub branch_moved: bool,
}

impl Failure {
    fn refused(reason: String) -> Self {
        Self {
            reason,
            passing: false,
            branch_moved: false,
        }
    }

    fn passing(reason: String) -> Self {
        Self {
            reason,
            passing: true,
            branch_moved: false,
        }
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.reason)
    }
}

/// A reason that was made by this crate and not read from a command is a refusal.
impl From<String> for Failure {
    fn from(reason: String) -> Self {
        Self::refused(reason)
    }
}

impl From<Failure> for String {
    fn from(failure: Failure) -> Self {
        failure.reason
    }
}

/// The largest file a delivery commits. Anything bigger is a dump or a build product left
/// behind, not source, and it would stay in the repository's history for good.
pub const LARGEST_FILE: u64 = 5 * 1024 * 1024;

/// What a BEAM that crashed leaves in the directory it ran in. It is a record of a stopped
/// run, never part of a change, so it is left out of the commit wherever it is.
const CRASH_DUMP: &str = "erl_crash.dump";

/// Stage the agent's work: everything except a crash dump, and nothing larger than
/// [`LARGEST_FILE`].
fn stage(workspace: &Path) -> Result<(), String> {
    let leave_out = format!(":(exclude,glob)**/{CRASH_DUMP}");
    run(
        &["git", "add", "-A", "--", ".", &leave_out],
        workspace,
        "",
        "git add",
    )?;
    let staged = run(
        &[
            "git",
            "-c",
            "core.quotepath=off",
            "diff",
            "--cached",
            "--name-only",
            "--diff-filter=ACMR",
        ],
        workspace,
        "",
        "git diff",
    )?;
    for name in staged {
        let size = std::fs::metadata(workspace.join(&name)).map_or(0, |m| m.len());
        if size > LARGEST_FILE {
            return Err(format!(
                "{name} is {size} bytes, over the {LARGEST_FILE}-byte limit for a committed file: delete it, or keep it out of the change"
            ));
        }
    }
    Ok(())
}

/// What a local commit made.
#[derive(Debug)]
pub struct Committed {
    /// The branch the commit is on, which is the one it will be pushed to.
    pub branch: String,
    /// Whether there is a commit to push. A revision that changed only the pull request's
    /// description has none: the branch is as the pull request already has it.
    pub made: std::cell::Cell<bool>,
    /// What kind of delivery this is.
    pub kind: Kind,
}

/// What a local commit amounts to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The agent's change, with a message the agent wrote.
    Work,
    /// A revision whose only job was to bring the base branch in: the merge commit made
    /// before the agent started is the commit, there is no message, and the pull request's
    /// description is left as it is.
    MergeOnly,
    /// A revision that only had to bring the base branch in, and the branch already holds it:
    /// there is nothing to push.
    NothingToBringIn,
}

/// The commit message the agent left, if it is one the repository's rule allows.
fn read_message(workspace: &Path) -> Result<String, String> {
    let message_path = workspace.join(MESSAGE_FILE);
    let message = std::fs::read_to_string(&message_path).map_err(|_| {
        format!("the agent left no commit message: it must write a conventional commit subject to {MESSAGE_FILE}")
    })?;
    let message = message.trim().to_owned();
    let subject = message.lines().next().unwrap_or_default().to_owned();
    if !is_conventional(&subject) {
        return Err(format!(
            "{MESSAGE_FILE} does not start with a conventional commit subject (type: description): {subject:?}"
        ));
    }
    Ok(message)
}

/// Why the agent's commit message cannot be used, if it cannot: none was left, or the
/// repository's rule refuses it.
#[must_use]
pub fn message_problem(workspace: &Path) -> Option<String> {
    read_message(workspace).err()
}

/// Whether the working tree differs from the head.
///
/// # Errors
///
/// Returns why git could not say.
pub fn tree_changed(workspace: &Path) -> Result<bool, String> {
    Ok(!run(
        &["git", "status", "--porcelain"],
        workspace,
        "",
        "git status",
    )?
    .is_empty())
}

/// What a revision was for, as a line a commit message can carry.
fn revision_purpose(revision: &contracts::v1alpha1::Revision) -> String {
    if !revision.failures.is_empty() {
        let names: Vec<&str> = revision
            .failures
            .iter()
            .map(|failure| failure.name.as_str())
            .collect();
        format!("Revised after: {}.", names.join(", "))
    } else if revision.base_moved.is_some() {
        "Revised to confirm the change still stands on the base branch.".to_owned()
    } else {
        "Revised after a request for changes.".to_owned()
    }
}

/// Make sure a message the commit can use is in [`MESSAGE_FILE`]. A revision whose tree
/// changed and whose message is missing or refused is not thrown away: the pull request's own
/// title, which is the subject of its head commit, is used, with a line saying what the
/// revision was for. Any other workload's message is left as it is, for the caller to refuse.
///
/// # Errors
///
/// Returns why the fallback could not be written or the tree read.
pub fn settle_message(workload: &Workload, workspace: &Path) -> Result<(), String> {
    let Some(revision) = workload.revision.as_ref() else {
        return Ok(());
    };
    if read_message(workspace).is_ok() || !tree_changed(workspace)? {
        return Ok(());
    }
    let title = run(
        &["git", "log", "-1", "--format=%s"],
        workspace,
        "",
        "git log",
    )?
    .join(" ");
    let title = title.trim();
    let title = if is_conventional(title) {
        title
    } else {
        "fix: revise the change"
    };
    let message = format!("{title}\n\n{}\n", revision_purpose(revision));
    std::fs::write(workspace.join(MESSAGE_FILE), message)
        .map_err(|error| format!("could not write {MESSAGE_FILE}: {error}"))
}

/// Commit what the agent did, on the branch it will be pushed to. Nothing is pushed and no
/// token is held: this is the part of delivery that can be done, and read, before anything
/// leaves the machine.
///
/// # Errors
///
/// Returns why there is nothing to commit: no message, one that is not conventional, or
/// no change.
///
/// # Panics
///
/// If the workload has no ticket. Reading a workload refuses one without it.
pub fn commit_locally(workload: &Workload, workspace: &Path) -> Result<Committed, String> {
    if let Some(kind) = base_only(workload, workspace)? {
        let branch = workload
            .revision
            .as_ref()
            .map(|revision| revision.branch.clone())
            .unwrap_or_default();
        if kind == Kind::MergeOnly {
            // The merge was made on the commit the run began at, which is detached.
            run(
                &["git", "switch", "-c", &branch],
                workspace,
                "",
                "git switch",
            )?;
        }
        return Ok(Committed {
            branch,
            made: std::cell::Cell::new(kind == Kind::MergeOnly),
            kind,
        });
    }
    settle_message(workload, workspace)?;
    let tree_unchanged = !tree_changed(workspace)?;
    // A revision that touched nothing and said nothing has no message because it has no
    // change, and saying only that the message is missing sends a person looking for the
    // wrong fault.
    if workload.revision.is_some()
        && tree_unchanged
        && !workspace.join(MESSAGE_FILE).exists()
        && written_description(workspace).is_none()
    {
        return Err(
            "the revision ended without a change: the agent changed no file and gave no new account of the change, so there is nothing to deliver"
                .to_owned(),
        );
    }
    let message = read_message(workspace)?;
    // A review reads the commit message as part of the change, so a revision that only
    // corrects what the change says about itself is delivered as a commit with no file
    // changes. A revision that says what the head already says did nothing, and an empty
    // commit would only restart the checks.
    let account_only = tree_unchanged
        && workload.revision.is_some()
        && run(
            &["git", "log", "-1", "--format=%B"],
            workspace,
            "",
            "git log",
        )?
        .join("\n")
        .trim()
            != message;
    // The description is kept out of the repository, so a revision that rewrote only it leaves
    // the tree untouched; it is still something to deliver, to the pull request and not to
    // its branch.
    let description_only = tree_unchanged
        && !account_only
        && workload.revision.is_some()
        && written_description(workspace).is_some();
    if tree_unchanged && !account_only && !description_only {
        return Err("the agent changed nothing, so there is nothing to deliver".to_owned());
    }

    // A revision goes on the pull request's own branch; any other workload on a
    // new one named for its ticket.
    let branch = branch_of(workload);
    if description_only {
        return Ok(Committed {
            branch,
            made: std::cell::Cell::new(false),
            kind: Kind::Work,
        });
    }
    run(
        &["git", "switch", "-c", &branch],
        workspace,
        "",
        "git switch",
    )?;
    stage(workspace)?;
    let mut commit = vec!["git", "commit", "-q", "-F", MESSAGE_FILE, "--cleanup=strip"];
    if account_only {
        commit.push("--allow-empty");
    }
    run(&commit, workspace, "", "git commit")?;
    Ok(Committed {
        branch,
        made: std::cell::Cell::new(true),
        kind: Kind::Work,
    })
}

/// Whether the workload is a revision that only had to bring the base branch in and the agent
/// left it at that: no failing check to fix, no commit message and no change to the files. The
/// merge commit made before the agent started is then the whole delivery, if there is one.
fn base_only(workload: &Workload, workspace: &Path) -> Result<Option<Kind>, String> {
    let Some(revision) = workload.revision.as_ref() else {
        return Ok(None);
    };
    if !revision.failures.is_empty()
        || workspace.join(MESSAGE_FILE).exists()
        || !run(
            &["git", "status", "--porcelain"],
            workspace,
            "",
            "git status",
        )?
        .is_empty()
    {
        return Ok(None);
    }
    let began_at = &workload
        .repository
        .as_ref()
        .expect("checked when read")
        .base_commit;
    let head = head_commit(workspace)?;
    Ok(Some(if head == *began_at {
        Kind::NothingToBringIn
    } else {
        Kind::MergeOnly
    }))
}

/// What the agent wrote in [`DESCRIPTION_FILE`], if it wrote anything.
fn written_description(workspace: &Path) -> Option<String> {
    std::fs::read_to_string(workspace.join(DESCRIPTION_FILE))
        .ok()
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
}

/// Rewrite the commit that was made locally from what the working tree and the message now
/// are, so a change fixed before it is pushed is still one commit.
///
/// # Errors
///
/// Returns why the commit could not be rewritten.
pub fn amend_locally(committed: &Committed, workspace: &Path) -> Result<(), String> {
    read_message(workspace)?;
    stage(workspace)?;
    if !committed.made.get() {
        // Nothing was committed, so there is nothing of this run's to amend: the head is the
        // pull request's own, which is never rewritten. A fix that left the files and the
        // message as they were (it touched only the description, which is kept out of the
        // repository) is nothing to commit: an empty commit would dismiss approvals and
        // restart the checks for no change.
        let staged_something = !run(
            &["git", "diff", "--cached", "--name-only"],
            workspace,
            "",
            "git diff",
        )?
        .is_empty();
        let head_message = run(
            &["git", "log", "-1", "--format=%B"],
            workspace,
            "",
            "git log",
        )?
        .join("\n");
        if !staged_something && head_message.trim() == read_message(workspace)? {
            return Ok(());
        }
        run(
            &["git", "switch", "-c", &committed.branch],
            workspace,
            "",
            "git switch",
        )?;
        run(
            &[
                "git",
                "commit",
                "-q",
                "--allow-empty",
                "-F",
                MESSAGE_FILE,
                "--cleanup=strip",
            ],
            workspace,
            "",
            "git commit",
        )?;
        committed.made.set(true);
        return Ok(());
    }
    run(
        &[
            "git",
            "commit",
            "-q",
            "--amend",
            "--allow-empty",
            "-F",
            MESSAGE_FILE,
            "--cleanup=strip",
        ],
        workspace,
        "",
        "git commit --amend",
    )?;
    Ok(())
}

/// The branch name a push is tried on before any work is done. It is the run's own, under the
/// same `heph/` namespace as the branch the work will go on, and is never created: the push
/// that uses it is a dry run.
fn probe_branch(workload: &Workload) -> String {
    format!("heph/push-check-{}", workload.id)
}

/// The pull request's description, as the implementer wrote it, kept in the workspace where a
/// review reads it: the file the implementer wrote is never committed, so a review's fresh
/// clone does not hold it.
///
/// # Errors
///
/// Returns why the description could not be read or kept.
pub fn fetch_description(
    url: &str,
    workspace: &Path,
    gh: &str,
    token: &str,
    tick: &mut Tick<'_>,
) -> Result<(), String> {
    let mut text = current_description(url, workspace, gh, token, tick)?;
    text.push('\n');
    std::fs::write(workspace.join(DESCRIPTION_FILE), text)
        .map_err(|e| format!("could not keep the pull request's description: {e}"))
}

/// The description the pull request has now.
fn current_description(
    url: &str,
    workspace: &Path,
    gh: &str,
    token: &str,
    tick: &mut Tick<'_>,
) -> Result<String, String> {
    // Reading is safe to repeat, and a blip of the host must not fail a finished run.
    retrying("reading the pull request's description", |_| {
        run_ticking(
            &[gh, "pr", "view", url, "--json", "body", "--jq", ".body"],
            workspace,
            token,
            "could not read the pull request's description",
            tick,
        )
    })
    .map(|lines| lines.join("\n"))
    .map_err(String::from)
}

/// Refuse a revision whose only delivery is a description that is the pull request's own,
/// word for word: it did nothing, and saying so is better than reporting a revision that
/// changed nothing as completed. A revision that made a commit has a change to deliver
/// whatever its description says.
///
/// # Errors
///
/// Returns why there is nothing to deliver, or why the current description could not be read.
pub fn refuse_unchanged_description(
    workload: &Workload,
    workspace: &Path,
    gh: &str,
    token: &str,
    deferred: &[Deferred],
    committed: &Committed,
    tick: &mut Tick<'_>,
) -> Result<(), String> {
    let Some(revision) = workload.revision.as_ref().filter(|_| !committed.made.get()) else {
        return Ok(());
    };
    let message = read_message(workspace)?;
    let resolution = read_resolution(workspace);
    let loads = crate::agent::loads_of(workspace);
    let proofs = crate::proof::read(workspace);
    let written = written_description(workspace);
    let description = Description {
        message: &message,
        written: written.as_deref(),
        deferred,
        resolution: &resolution,
        loads: &loads,
        proofs: &proofs,
    };
    let number = workload.ticket.as_ref().map_or(0, |ticket| ticket.number);
    let new = body(workload, &description, number);
    let current = current_description(&revision.pull_request_url, workspace, gh, token, tick)?;
    // The host keeps the line endings of whatever was typed in a browser, and a trailing
    // blank line means nothing.
    let same = |text: &str| {
        text.lines()
            .map(str::trim_end)
            .collect::<Vec<_>>()
            .join("\n")
            .trim()
            .to_owned()
    };
    if same(&new) == same(&current) {
        return Err(
            "the agent changed nothing, so there is nothing to deliver: the description it wrote is the pull request's own".to_owned(),
        );
    }
    Ok(())
}

/// Whether the token can push to the repository, found out before an agent starts and
/// anything is spent. It does a dry-run push of the base commit to a throwaway branch name,
/// the way and with the credential the real push will use. A dry run makes the host
/// authenticate the push and say what it would do, and sends no objects and updates no ref, so
/// nothing is written to the repository.
///
/// # Errors
///
/// Returns what the host said, and what to check, when the push is refused.
///
/// # Panics
///
/// If the workload has no repository. Reading a workload refuses one without it.
pub fn check_push(
    workload: &Workload,
    workspace: &Path,
    gh: &str,
    token: &str,
    tick: &mut Tick<'_>,
) -> Result<(), String> {
    let repository = workload.repository.as_ref().expect("checked when read");
    let helper = format!("credential.helper=!{gh} auth git-credential");
    let refspec = format!(
        "{}:refs/heads/{}",
        repository.base_commit,
        probe_branch(workload)
    );
    run_ticking(
        &[
            "git",
            "-c",
            "credential.helper=",
            "-c",
            &helper,
            "push",
            "--dry-run",
            "origin",
            &refspec,
        ],
        workspace,
        token,
        "the run cannot push to the repository, so it was not started",
        tick,
    )
    .map(|_| ())
    .map_err(|said| {
        format!(
            "{said}. Check that the token the run holds has write access to {}/{}.",
            repository.owner, repository.name
        )
    })
}

/// How big a change is.
#[derive(Debug, PartialEq, Eq)]
struct Size {
    files: i32,
    added: i32,
    deleted: i32,
}

/// What `git diff --numstat` says: a line for each file, its lines added and its lines deleted,
/// or dashes for a file git does not count lines of. Nothing is a size when no file changed or
/// a line is not one of those, so that an error message is never mistaken for a count.
fn read_numstat(text: &str) -> Option<Size> {
    let mut size = Size {
        files: 0,
        added: 0,
        deleted: 0,
    };
    for line in text.lines().filter(|line| !line.is_empty()) {
        let mut parts = line.splitn(3, '\t');
        let (added, deleted, _path) = (parts.next()?, parts.next()?, parts.next()?);
        let count = |part: &str| -> Option<i32> {
            if part == "-" {
                Some(0)
            } else {
                part.parse().ok()
            }
        };
        size.added = size.added.saturating_add(count(added)?);
        size.deleted = size.deleted.saturating_add(count(deleted)?);
        size.files += 1;
    }
    (size.files > 0).then_some(size)
}

/// How big the delivered commit's change is against the commit the run started from. A size
/// that cannot be read is not one: delivering never waits on it.
fn change_size(workspace: &Path, base_commit: &str) -> Option<Size> {
    let lines = run(
        &["git", "diff", "--numstat", base_commit, "HEAD"],
        workspace,
        "",
        "git diff",
    )
    .ok()?;
    read_numstat(&lines.join("\n"))
}

/// The commit the workspace is at.
fn head_commit(workspace: &Path) -> Result<String, String> {
    Ok(run(
        &["git", "rev-parse", "HEAD"],
        workspace,
        "",
        "git rev-parse",
    )?
    .join("")
    .trim()
    .to_owned())
}

/// The change from `base` to the head, as `git diff` writes it with no lines of context, and
/// whether it was longer than [`crate::scan::DIFF_LIMIT`] and so was read only that far.
fn read_diff(workspace: &Path, base: &str) -> Result<(String, bool), String> {
    use std::io::Read as _;
    use std::process::Stdio;
    let mut child = Command::new("git")
        .current_dir(workspace)
        .args([
            "-c",
            "core.quotepath=false",
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--unified=0",
            base,
            "HEAD",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("git diff: {e}"))?;
    let mut read = Vec::new();
    let limit = crate::scan::DIFF_LIMIT;
    if let Some(out) = child.stdout.take() {
        out.take(limit as u64 + 1)
            .read_to_end(&mut read)
            .map_err(|e| format!("git diff: {e}"))?;
    }
    let cut = read.len() > limit;
    if cut {
        // What is left of the change is not read, and git is not waited on to write it.
        let _ = child.kill();
        read.truncate(limit);
    }
    let status = child.wait().map_err(|e| format!("git diff: {e}"))?;
    if !cut && !status.success() {
        let mut said = String::new();
        if let Some(mut err) = child.stderr.take() {
            let _ = err.read_to_string(&mut said);
        }
        return Err(format!("git diff: {}", said.trim()));
    }
    Ok((String::from_utf8_lossy(&read).into_owned(), cut))
}

/// Why a push is not made, and what was to be pushed, for the record's list of what was refused.
#[derive(Debug)]
pub struct Blocked {
    pub what: String,
    pub reason: String,
}

/// Read what is about to be pushed for a secret: the change against its base commit, the commit
/// messages, and the title and description the pull request is to be opened with. What is found
/// stops the push, and the reason names the kind and the place and never the secret. Where the
/// change cannot be read the push is stopped too: a push that could not be read is not one that
/// was read.
///
/// # Errors
///
/// Returns the refusal when anything is found or the change could not be read.
///
/// # Panics
///
/// If the workload has no repository. Reading a workload refuses one without it.
pub fn check_outgoing(
    workload: &Workload,
    workspace: &Path,
    deferred: &[Deferred],
    committed: &Committed,
    redactor: &Redactor,
) -> Result<(), Blocked> {
    let repository = workload.repository.as_ref().expect("checked when read");
    let what = format!("push of {}", committed.branch);
    let blocked = |reason: String| Blocked {
        what: what.clone(),
        reason,
    };
    let scanner = crate::scan::Scanner::new(redactor);
    let mut found = Vec::new();
    let mut cut = None;
    if committed.made.get() {
        let (diff, was_cut) = read_diff(workspace, &repository.base_commit).map_err(|why| {
            blocked(format!(
                "nothing was pushed: the change could not be read to check it for secrets ({why})"
            ))
        })?;
        if was_cut {
            cut = Some(crate::scan::DIFF_LIMIT);
            say(&format!(
                "the change is larger than {} bytes: only the first {} bytes were read for secrets",
                crate::scan::DIFF_LIMIT,
                crate::scan::DIFF_LIMIT
            ));
        }
        found.extend(scanner.diff(&diff));
        let range = format!("{}..HEAD", repository.base_commit);
        let messages = run(
            &["git", "log", "--format=%B", &range],
            workspace,
            "",
            "git log",
        )
        .map_err(|why| {
            blocked(format!(
                "nothing was pushed: the commit messages could not be read to check them for secrets ({why})"
            ))
        })?;
        found.extend(scanner.text(&messages.join("\n"), "commit message"));
    }
    if committed.kind == Kind::Work
        && let Ok(message) = read_message(workspace)
    {
        let resolution = read_resolution(workspace);
        let loads = crate::agent::loads_of(workspace);
        let proofs = crate::proof::read(workspace);
        let written = written_description(workspace);
        let description = Description {
            message: &message,
            written: written.as_deref(),
            deferred,
            resolution: &resolution,
            loads: &loads,
            proofs: &proofs,
        };
        let number = workload.ticket.as_ref().map_or(0, |ticket| ticket.number);
        found.extend(scanner.text(
            message.lines().next().unwrap_or_default(),
            "pull request title",
        ));
        found.extend(scanner.text(
            &body(workload, &description, number),
            "pull request description",
        ));
    }
    if found.is_empty() {
        Ok(())
    } else {
        Err(blocked(crate::scan::refusal(&found, cut)))
    }
}

/// Push a commit that was made locally, and open the pull request, or for a revision update
/// the one that exists.
///
/// # Errors
///
/// Returns why it could not be pushed or the pull request opened or updated.
///
/// # Panics
///
/// If the workload has no ticket or repository. Reading a workload refuses one
/// without them.
pub fn push_and_open(
    workload: &Workload,
    workspace: &Path,
    gh: &str,
    token: &str,
    deferred: &[Deferred],
    committed: &Committed,
    tick: &mut Tick<'_>,
) -> Result<Delivered, String> {
    let branch = committed.branch.clone();
    // What the push puts on the branch, which is what the run says it delivered.
    let pushed = if committed.made.get() {
        head_commit(workspace)?
    } else {
        String::new()
    };

    if committed.made.get() {
        // Only a revision goes on a branch that is already the pull request's, and so one that
        // another run may have added to; a first run's branch is its own, and one that exists
        // already is not something to merge into.
        push_branch(
            workspace,
            gh,
            token,
            &branch,
            workload.revision.is_some(),
            tick,
        )?;
    }
    if committed.kind != Kind::Work {
        // The pull request is as it was, with the merge on it.
        let revision = workload.revision.as_ref().expect("a revision made it");
        return Ok(Delivered::Open(PullRequestOpened {
            url: revision.pull_request_url.clone(),
            number: revision.pull_request_number,
            head_branch: branch,
            nothing_pushed: false,
            commit: pushed,
            ..Default::default()
        }));
    }
    let message = read_message(workspace)?;

    let resolution = read_resolution(workspace);
    let loads = crate::agent::loads_of(workspace);
    let proofs = crate::proof::read(workspace);
    let written = written_description(workspace);
    let description = Description {
        message: &message,
        written: written.as_deref(),
        deferred,
        resolution: &resolution,
        loads: &loads,
        proofs: &proofs,
    };

    // A revision's pull request exists, and the push above put the work on it. The push
    // is a plain one, so a branch that has moved is refused, never forced. The
    // description is then made from this revision's own account, so it cannot go on
    // saying what an earlier head did: the reviews read it as part of the change. It is
    // done after the push, so a push that was refused leaves the description describing
    // the head the pull request still has.
    if let Some(revision) = workload.revision.as_ref() {
        update_pull_request(workload, workspace, gh, token, revision, &description, tick)?;
        return Ok(Delivered::Open(PullRequestOpened {
            url: revision.pull_request_url.clone(),
            number: revision.pull_request_number,
            head_branch: branch,
            nothing_pushed: !committed.made.get(),
            commit: pushed,
            ..Default::default()
        }));
    }

    match open_pull_request(workload, workspace, gh, token, &branch, &description, tick) {
        Ok(opened) => {
            let base = workload
                .repository
                .as_ref()
                .map_or("", |repository| repository.base_commit.as_str());
            let size = change_size(workspace, base);
            Ok(Delivered::Open(PullRequestOpened {
                commit: pushed,
                files_changed: size.as_ref().map_or(0, |size| size.files),
                lines_added: size.as_ref().map_or(0, |size| size.added),
                lines_deleted: size.as_ref().map_or(0, |size| size.deleted),
                ..opened
            }))
        }
        // The work is on the host and only the pull request is missing, so what it takes to
        // open one is kept either way.
        Err(why) => {
            let body = std::fs::read_to_string(write_body(workload, workspace, &description)?)
                .map_err(|e| format!("{why}; and the description could not be read back: {e}"))?;
            Ok(Delivered::PushedOnly {
                pushed: PushedBranch {
                    branch,
                    title: message.lines().next().unwrap_or_default().to_owned(),
                    body,
                },
                passing: why.passing,
                why: why.reason,
            })
        }
    }
}

/// What delivering a run's work came to.
pub enum Delivered {
    /// The pull request is open.
    Open(PullRequestOpened),
    /// The branch is pushed and its pull request could not be opened. `passing` says the
    /// failure is one that passes by itself, so opening it later is expected to work; a
    /// refusal says the same again until a person changes something.
    PushedOnly {
        pushed: PushedBranch,
        why: String,
        passing: bool,
    },
}

/// Whether a refused push said that the branch has commits this one lacks.
fn is_non_fast_forward(reason: &str) -> bool {
    reason.contains("non-fast-forward")
        || reason.contains("fetch first")
        || reason.contains("[rejected]")
}

fn words(command: &[String]) -> Vec<&str> {
    command.iter().map(String::as_str).collect()
}

/// Push the branch. A push the host refuses because the branch gained commits is not the end:
/// the branch is fetched, and the commits it gained are merged in and the push tried once more.
/// A push is never forced. Where the new commits cannot be merged, the reason says so, and
/// that the branch is untouched.
fn push_branch(
    workspace: &Path,
    gh: &str,
    token: &str,
    branch: &str,
    merge_what_it_gained: bool,
    tick: &mut Tick<'_>,
) -> Result<(), String> {
    let helper = format!("credential.helper=!{gh} auth git-credential");
    let with_credential = |rest: &[&str]| -> Vec<String> {
        ["git", "-c", "credential.helper=", "-c", &helper]
            .iter()
            .chain(rest)
            .map(|word| (*word).to_owned())
            .collect()
    };
    let push = with_credential(&["push", "origin", branch]);
    // Pushing the same commit again is safe, so a push that failed in a passing way is tried
    // again.
    let refused = match retrying("the push", |_| {
        run_ticking(
            &words(&push),
            workspace,
            token,
            &format!("could not push {branch}"),
            tick,
        )
    }) {
        Ok(_) => return Ok(()),
        Err(failure) if merge_what_it_gained && failure.branch_moved => failure.reason,
        Err(failure) => return Err(failure.reason),
    };
    let remote = format!("refs/remotes/origin/{branch}");
    let refspec = format!("+refs/heads/{branch}:{remote}");
    let fetch = with_credential(&["fetch", "origin", &refspec]);
    retrying("fetching the moved branch", |_| {
        run_ticking(
            &words(&fetch),
            workspace,
            token,
            &format!(
                "{branch} moved while the run worked, and it could not be fetched to merge in"
            ),
            tick,
        )
    })?;
    let message = format!("Merge branch '{branch}' of origin into {branch}");
    let merged = run_ticking(
        &[
            "git",
            "-c",
            "user.name=Hephaestium",
            "-c",
            "user.email=hephaestium@users.noreply.invalid",
            "-c",
            "commit.gpgsign=false",
            "merge",
            "--no-edit",
            "-m",
            &message,
            &remote,
        ],
        workspace,
        token,
        "git merge",
        tick,
    );
    if let Err(cause) = merged {
        let aborted = run(
            &["git", "merge", "--abort"],
            workspace,
            token,
            "git merge --abort",
        );
        let conflicted = cause.reason.to_lowercase().contains("conflict");
        let what = if conflicted {
            "the commits it gained conflict with this run's".to_owned()
        } else {
            format!("the commits it gained could not be merged ({cause})")
        };
        let left = match aborted {
            Ok(_) => String::new(),
            Err(e) => format!(
                "; the merge could not be abandoned either, so the workspace is left mid-merge ({e})"
            ),
        };
        return Err(format!(
            "{branch} moved while the run worked, and {what}, so nothing was pushed ({refused}){left}"
        ));
    }
    retrying("the push", |_| {
        run_ticking(
            &words(&push),
            workspace,
            token,
            &format!(
                "{branch} moved while the run worked and was merged in, but could not be pushed"
            ),
            tick,
        )
    })
    .map(|_| ())
    .map_err(String::from)
}

/// How many times a step that talks to the code host after the work is done is tried in all.
const HOST_TRIES: u32 = 3;

/// The wait before the second try, in milliseconds; the wait before the third is four times it.
/// `HEPH_HOST_RETRY_UNIT_MS` replaces it, so a test need not wait in real time.
fn host_retry_unit() -> u64 {
    std::env::var("HEPH_HOST_RETRY_UNIT_MS")
        .ok()
        .and_then(|text| text.parse().ok())
        .unwrap_or(2_000)
}

/// Whether what a failed command printed says its failure passes by itself. The host's own
/// status settles it when there is one: a 5xx passes and anything else does not, whatever else
/// the output quotes, such as a title that mentions a timeout. With no status the words of a
/// dropped connection decide.
fn output_passes(output: &str) -> bool {
    let lower = output.to_lowercase();
    if let Some(status) = http_status(&lower) {
        return (500..600).contains(&status);
    }
    lower.contains("error: 5")
        || lower.contains("timed out")
        || lower.contains("timeout")
        || lower.contains("connection reset")
        || lower.contains("connection refused")
        || lower.contains("bad gateway")
        || lower.contains("service unavailable")
        || lower.contains("gateway time-out")
}

/// The first `HTTP nnn` status in `lower`, which is already in lower case.
fn http_status(lower: &str) -> Option<u16> {
    lower.match_indices("http ").find_map(|(at, _)| {
        let digits: String = lower[at + 5..]
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        (digits.len() == 3).then(|| digits.parse().ok()).flatten()
    })
}

/// Try a step that talks to the code host up to [`HOST_TRIES`] times in all, waiting 2 seconds
/// and then 8 between tries, when it fails in a way that passes. The work is already done by
/// then, and a blip of the host must not fail a run that has finished it. `step` is given how
/// many tries came before, so one that is not safe to repeat blindly can look first. A failure
/// that is not passing, or the last try's, is returned.
fn retrying<T>(what: &str, mut step: impl FnMut(u32) -> Result<T, Failure>) -> Result<T, Failure> {
    let mut before = 0;
    loop {
        match step(before) {
            Err(Failure {
                reason,
                passing: true,
                ..
            }) if before + 1 < HOST_TRIES => {
                let wait = host_retry_unit() * if before == 0 { 1 } else { 4 };
                say(&format!(
                    "{what} failed in a way that passes ({reason}); trying again in {wait} ms, try {} of {HOST_TRIES}",
                    before + 2
                ));
                let deadline = std::time::Instant::now() + std::time::Duration::from_millis(wait);
                while std::time::Instant::now() < deadline && !heph::process::cancelled() {
                    std::thread::sleep(
                        std::time::Duration::from_millis(50)
                            .min(deadline.saturating_duration_since(std::time::Instant::now())),
                    );
                }
                before += 1;
            }
            other => return other,
        }
    }
}

/// The address of the open pull request a branch already has, if it has one.
fn existing_pull_request(
    workspace: &Path,
    gh: &str,
    token: &str,
    repository: &str,
    branch: &str,
    tick: &mut Tick<'_>,
) -> Result<Option<String>, String> {
    let lines = run_ticking(
        &[
            gh, "pr", "list", "--repo", repository, "--head", branch, "--state", "open", "--json",
            "url", "--jq", ".[].url",
        ],
        workspace,
        token,
        "could not look for an existing pull request",
        tick,
    )?;
    Ok(lines.into_iter().find(|line| line.starts_with("http")))
}

/// Write the description of a pull request to a file beside the workspace, for `gh`.
fn write_body(
    workload: &Workload,
    workspace: &Path,
    description: &Description<'_>,
) -> Result<PathBuf, String> {
    let ticket = workload.ticket.clone().unwrap_or_default();
    let body_path = workspace.with_file_name(format!("{}.pr-body.md", workload.id));
    std::fs::write(&body_path, body(workload, description, ticket.number))
        .map_err(|e| format!("could not write the pull request's body: {e}"))?;
    Ok(body_path)
}

/// Set the title and description of the pull request a revision was pushed to.
fn update_pull_request(
    workload: &Workload,
    workspace: &Path,
    gh: &str,
    token: &str,
    revision: &contracts::v1alpha1::Revision,
    description: &Description<'_>,
    tick: &mut Tick<'_>,
) -> Result<(), String> {
    let subject = description.message.lines().next().unwrap_or_default();
    let repository = workload.repository.as_ref().expect("checked when read");
    let repository_name = format!("{}/{}", repository.owner, repository.name);
    let body_path = write_body(workload, workspace, description)?;
    // Setting the title and description again to the same text is safe.
    retrying("updating the pull request", |_| {
        run_ticking(
            &[
                gh,
                "pr",
                "edit",
                &revision.pull_request_number.to_string(),
                "--repo",
                &repository_name,
                "--title",
                subject,
                "--body-file",
                &body_path.display().to_string(),
            ],
            workspace,
            token,
            "the work was pushed, but could not update the pull request",
            tick,
        )
    })?;
    Ok(())
}

/// Open the pull request for a branch that was pushed.
fn open_pull_request(
    workload: &Workload,
    workspace: &Path,
    gh: &str,
    token: &str,
    branch: &str,
    description: &Description<'_>,
    tick: &mut Tick<'_>,
) -> Result<PullRequestOpened, Failure> {
    let subject = description.message.lines().next().unwrap_or_default();
    let repository = workload.repository.as_ref().expect("checked when read");
    let body_path = write_body(workload, workspace, description)?;
    let repository_name = format!("{}/{}", repository.owner, repository.name);
    // A call that failed in a passing way may still have opened the pull request, so before
    // each new try the branch is looked at, and a pull request it already has is the result:
    // none is opened twice.
    let lines = retrying("opening the pull request", |before| {
        if before > 0
            && let Some(url) =
                existing_pull_request(workspace, gh, token, &repository_name, branch, tick)?
        {
            return Ok(vec![url]);
        }
        run_ticking(
            &[
                gh,
                "pr",
                "create",
                "--repo",
                &repository_name,
                "--head",
                branch,
                "--base",
                &repository.base_branch,
                "--title",
                subject,
                "--body-file",
                &body_path.display().to_string(),
            ],
            workspace,
            token,
            "could not open the pull request",
            tick,
        )
    })?;

    Ok(opened_from(&lines, branch)?)
}

/// For a ticket the base already fixes: a draft pull request that changes nothing, saying what
/// landed the fix and what the run looked at, for a person to read and close. Its branch is its
/// own, so that a later run of the ticket never meets it.
///
/// # Errors
///
/// Returns why it could not be pushed or opened.
///
/// # Panics
///
/// If the workload has no repository; reading a workload refuses one without.
pub fn open_resolved_draft(
    workload: &Workload,
    workspace: &Path,
    gh: &str,
    token: &str,
    commit: &str,
    checked: &str,
    tick: &mut Tick<'_>,
) -> Result<PullRequestOpened, String> {
    let repository = workload.repository.as_ref().expect("checked when read");
    let name = format!("{}/{}", repository.owner, repository.name);
    let ticket = workload.ticket.clone().unwrap_or_default();
    let branch = format!("{}-already-fixed", branch_of(workload));
    let title = format!(
        "chore: #{} is already fixed on the base branch",
        ticket.number
    );
    run(
        &["git", "switch", "-c", &branch],
        workspace,
        "",
        "git switch",
    )?;
    run(
        &["git", "commit", "-q", "--allow-empty", "-m", &title],
        workspace,
        "",
        "git commit",
    )?;
    push_branch(workspace, gh, token, &branch, false, tick)?;
    // The pull request that landed the commit, when the host knows of one. Not knowing leaves
    // the commit, which is enough to find it.
    let endpoint = format!("repos/{name}/commits/{commit}/pulls");
    let landed = run_ticking(
        &[gh, "api", &endpoint, "--jq", ".[0].html_url // empty"],
        workspace,
        token,
        "could not ask which pull request landed the commit",
        tick,
    )
    .ok()
    .and_then(|lines| lines.into_iter().find(|line| line.starts_with("http")))
    .map_or_else(String::new, |url| format!(", from {url}"));
    let body = format!(
        "The base branch already holds what this ticket asks for, by commit {commit}{landed}. This pull request changes nothing: it is a draft for a person to read and close.\n\n## What the run checked\n\n{checked}\n\nRefs #{}\n",
        ticket.number
    );
    let body_file = workspace.join(".git").join("heph-already-fixed.md");
    std::fs::write(&body_file, body)
        .map_err(|e| format!("could not write {}: {e}", body_file.display()))?;
    let lines = retrying("opening the draft pull request", |before| {
        if before > 0
            && let Some(url) = existing_pull_request(workspace, gh, token, &name, &branch, tick)?
        {
            return Ok(vec![url]);
        }
        run_ticking(
            &[
                gh,
                "pr",
                "create",
                "--draft",
                "--repo",
                &name,
                "--head",
                &branch,
                "--base",
                &repository.base_branch,
                "--title",
                &title,
                "--body-file",
                &body_file.display().to_string(),
            ],
            workspace,
            token,
            "could not open the draft pull request",
            tick,
        )
    })?;
    opened_from(&lines, &branch)
}

/// The pull request `gh` says it opened.
fn opened_from(lines: &[String], branch: &str) -> Result<PullRequestOpened, String> {
    let url = lines
        .iter()
        .rev()
        .find(|line| line.starts_with("http"))
        .cloned()
        .ok_or("could not open the pull request: gh did not print its address")?;
    let number = url
        .rsplit('/')
        .next()
        .and_then(|last| last.parse::<i64>().ok())
        .ok_or_else(|| format!("could not open the pull request: no number in {url}"))?;
    Ok(PullRequestOpened {
        url,
        number,
        head_branch: branch.to_owned(),
        nothing_pushed: false,
        commit: String::new(),
        ..Default::default()
    })
}

/// What the agent said about how much of the ticket its change resolves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolution {
    /// Everything the ticket asks, and nothing remains: the pull request may close it.
    Complete,
    /// Some of it. What remains, if the agent said.
    Partial(Option<String>),
    /// The agent did not say, or said something else: the pull request only refers to the
    /// ticket.
    Unsaid,
}

/// Read what the agent left in [`RESOLUTION_FILE`]. Only the single word `complete`, in
/// any case and with any whitespace around it, is a claim that the ticket is resolved:
/// anything else (more words, another word, an empty file, no file) is not.
fn read_resolution(workspace: &Path) -> Resolution {
    let Ok(text) = std::fs::read_to_string(workspace.join(RESOLUTION_FILE)) else {
        return Resolution::Unsaid;
    };
    let text = text.trim();
    if text.eq_ignore_ascii_case("complete") {
        return Resolution::Complete;
    }
    let (word, rest) = text.split_once(':').unwrap_or((text, ""));
    if word.trim().eq_ignore_ascii_case("partial") {
        let rest = rest.trim();
        return Resolution::Partial((!rest.is_empty()).then(|| rest.to_owned()));
    }
    Resolution::Unsaid
}

/// The commit the agent says already fixes the ticket on the base branch, when
/// [`RESOLUTION_FILE`] says `resolved-by: <commit>`. Only a commit's hexadecimal name counts, so
/// text that is not one is never put in front of a person as a commit.
#[must_use]
pub fn resolved_by(workspace: &Path) -> Option<String> {
    let text = std::fs::read_to_string(workspace.join(RESOLUTION_FILE)).ok()?;
    let (word, rest) = text.trim().split_once(':')?;
    if !word.trim().eq_ignore_ascii_case("resolved-by") {
        return None;
    }
    let commit = rest.trim();
    ((7..=64).contains(&commit.len()) && commit.chars().all(|c| c.is_ascii_hexdigit()))
        .then(|| commit.to_owned())
}

/// What goes in the pull request's description besides the agent's message.
struct Description<'a> {
    message: &'a str,
    /// What the agent wrote in the description file, if it wrote one.
    written: Option<&'a str>,
    deferred: &'a [Deferred],
    resolution: &'a Resolution,
    /// The artificial loads the run made, as they were noted.
    loads: &'a [contracts::v1alpha1::Load],
    /// What the red-first check found of the tests the run added.
    proofs: &'a crate::proof::Found,
}

/// What was found of the tests the change added: each with what running it without and with the
/// change said, and what is flagged. Nothing when there is nothing to say.
fn tests_section(found: &crate::proof::Found) -> String {
    if found.proofs.is_empty() && !found.untested {
        return String::new();
    }
    let mut text = String::from("## Tests\n\n");
    for proof in &found.proofs {
        let said = match proof.verdict {
            crate::proof::Proved::Proven => {
                "proven: it fails without the change and passes with it".to_owned()
            }
            crate::proof::Proved::PassesOnBase => {
                "NOT PROVEN: it passes without the change, so it does not show it".to_owned()
            }
            crate::proof::Proved::FailsOnChange => "FAILS with the change".to_owned(),
            crate::proof::Proved::CouldNotRun => "could not be run, so it is not proven".to_owned(),
        };
        let _ = writeln!(
            text,
            "- `{}`: {said} (without the change {}, with it {}).",
            proof.path,
            proof.base.words(),
            proof.change.words()
        );
    }
    if found.untested {
        text.push_str(
            "- NOT PROVEN: the change touches code that has tests to run, and adds or changes no test.\n",
        );
    }
    text.push('\n');
    text
}

/// A gate the workspace could not run and left to a check on the pull request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deferred {
    /// The gate's name in the manifest.
    pub gate: String,
    /// Why it was not run.
    pub reason: String,
    /// The check that the repository says exercises the same work.
    pub ci_check: String,
}

/// The pull request's body: the message's body, what the workspace could not run
/// and left to the pull request's checks, what the agent says is not resolved, who
/// approved the ticket and when, and a last line that closes the ticket or only refers
/// to it.
fn body(workload: &Workload, description: &Description<'_>, number: i64) -> String {
    let Description {
        message,
        written,
        deferred,
        resolution,
        loads,
        proofs,
    } = description;
    // The description the agent wrote is the pull request's account; without one, the
    // commit message's body is.
    let rest =
        written.unwrap_or_else(|| message.split_once('\n').map_or("", |(_, rest)| rest.trim()));
    let approval = workload.approval.clone().unwrap_or_default();
    let when = approval
        .approved_at
        .map(|t| rfc3339(t.seconds))
        .unwrap_or_default();
    let mut text = String::new();
    if !rest.is_empty() {
        text.push_str(rest);
        text.push_str("\n\n");
    }
    if !deferred.is_empty() {
        text.push_str(
            "Gates not run in the workspace, left to the checks on this pull request:\n\n",
        );
        for left in *deferred {
            let _ = writeln!(
                text,
                "- `{}`: {}. The repository says the check `{}` runs the same work.",
                left.gate, left.reason, left.ci_check
            );
        }
        text.push('\n');
    }
    text.push_str(&tests_section(proofs));
    if !loads.is_empty() {
        text.push_str("## Load\n\n");
        for load in *loads {
            if load.refused.is_empty() {
                let _ = writeln!(
                    text,
                    "- `{}`: {} loops for {:.0} seconds, load average {:.2} before and {:.2} after.",
                    load.command, load.loops, load.seconds, load.load_before, load.load_after
                );
            } else {
                let _ = writeln!(
                    text,
                    "- `{}`: no load was made, because {} (load average {:.2}).",
                    load.command, load.refused, load.load_before
                );
            }
        }
        text.push('\n');
    }
    // The last line closes the ticket only when the agent says it resolves all of it.
    // Otherwise it refers to the ticket, and says what the agent said remains.
    if let Resolution::Partial(remaining) = resolution {
        let _ = writeln!(
            text,
            "## What remains\n\n{}\n",
            remaining
                .as_deref()
                .unwrap_or("the agent did not say what remains")
        );
    }
    // An epic is never closed by a pull request: what its parts add up to is for a person
    // to judge complete. One that resolves everything the agent was asked on it says so.
    let epic = workload.ticket.as_ref().is_some_and(|t| t.sub_issues > 0);
    let complete = matches!(resolution, Resolution::Complete);
    if epic && complete {
        text.push_str(
            "This ticket is an epic, so a pull request does not close it: a person judges it complete.\n\n",
        );
    }
    // Where the ticket is judged after the merge, the merge must not close it: a closed ticket is
    // not judged, so the agent's own claim would stand in place of the evidence.
    let judged = workload.judged_after_merge;
    if judged && complete && !epic {
        text.push_str(
            "The agent says this resolves the whole ticket. The ticket is judged once this merges, against what is on the default branch, and is closed then if the evidence decides.\n\n",
        );
    }
    let keyword = if complete && !epic && !judged {
        "Closes"
    } else {
        "Refs"
    };
    let _ = write!(
        text,
        "Approved by {} at {when}.\n\n{keyword} #{number}\n",
        approval.approved_by
    );
    text
}

/// Seconds since the epoch as `YYYY-MM-DDTHH:MM:SSZ`.
fn rfc3339(seconds: i64) -> String {
    let days = seconds.div_euclid(86_400);
    let time = seconds.rem_euclid(86_400);
    // Civil date from a day count (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        time / 3600,
        time % 3600 / 60,
        time % 60
    )
}

#[cfg(test)]
mod tests {
    use heph::process::Streamed;

    use super::{Go, Size, Tick, current_description, failure_of, host_said, read_numstat};

    #[test]
    fn a_command_that_did_not_end_in_its_time_passes_and_one_that_was_stopped_does_not() {
        assert!(failure_of("the push", Streamed::TimedOut, "", "token").passing);
        for ended in [Streamed::Stopped, Streamed::Cancelled] {
            let failure = failure_of("the push", ended, "", "token");
            assert!(!failure.passing && !failure.branch_moved, "{failure:?}");
        }
    }

    #[test]
    fn a_push_refused_because_the_branch_moved_says_so_and_no_other_failure_does() {
        let moved = failure_of(
            "the push",
            Streamed::Exited(1),
            " ! [rejected]        b -> b (fetch first)\nerror: failed to push some refs",
            "token",
        );
        assert!(moved.branch_moved && !moved.passing, "{moved:?}");
        let denied = failure_of(
            "the push",
            Streamed::Exited(1),
            "remote: Permission to a/b.git denied to c.",
            "token",
        );
        assert!(!denied.branch_moved && !denied.passing, "{denied:?}");
        let down = failure_of("the push", Streamed::Exited(1), "error: HTTP 502", "token");
        assert!(down.passing && !down.branch_moved, "{down:?}");
    }

    #[test]
    fn numstat_is_counted_as_files_and_lines_and_a_binary_file_is_a_file_with_no_lines() {
        let text = "3\t1\tsrc/a.rs\n10\t0\tdocs/b.md\n-\t-\tlogo.png\n";
        assert_eq!(
            read_numstat(text),
            Some(Size {
                files: 3,
                added: 13,
                deleted: 1
            })
        );
    }

    #[test]
    fn nothing_changed_or_a_line_that_is_not_numstat_is_not_a_size() {
        assert_eq!(read_numstat(""), None);
        assert_eq!(read_numstat("fatal: bad revision\n"), None);
    }

    #[test]
    fn what_the_host_said_has_the_token_taken_out_and_is_capped() {
        let token = "ghs_0123456789abcdef";
        let stderr = format!(
            "hint: some advice\nremote: Permission to a/b.git denied to c.\nfatal: unable to access 'https://x:{token}@github.com/a/b.git/': error: 403\n"
        );
        let said = host_said(&stderr, token);
        assert!(!said.contains(token), "{said}");
        assert!(said.contains("[redacted: GITHUB_TOKEN]"), "{said}");
        assert!(said.contains("Permission to a/b.git denied"), "{said}");
        assert!(!said.contains("hint:"), "{said}");

        let long = "x".repeat(5000);
        assert!(host_said(&long, token).chars().count() < 900);
    }

    #[test]
    fn reading_the_description_is_tried_again_after_a_passing_failure() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = std::env::temp_dir().join(format!("heph-read-retry-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a directory");
        let gh = dir.join("gh");
        std::fs::write(
            &gh,
            "#!/bin/sh\necho x >> \"$(dirname \"$0\")/calls\"\n\
             if [ \"$(wc -l < \"$(dirname \"$0\")/calls\")\" -lt 3 ]; then echo 'HTTP 504: Gateway Timeout' >&2; exit 1; fi\n\
             echo the body\n",
        )
        .expect("a script");
        std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).expect("to chmod");
        // SAFETY: no other test in this binary reads or writes this variable.
        unsafe { std::env::set_var("HEPH_HOST_RETRY_UNIT_MS", "1") };
        let mut nothing = || Go::On;
        let mut tick = Tick {
            every: super::TIMEOUT,
            call: &mut nothing,
        };
        let body = current_description(
            "https://example.invalid/pull/1",
            &dir,
            gh.to_str().expect("a path"),
            "token",
            &mut tick,
        );
        assert_eq!(body.as_deref(), Ok("the body"));
        let calls = std::fs::read_to_string(dir.join("calls")).expect("calls");
        assert_eq!(calls.lines().count(), 3);
        std::fs::remove_dir_all(&dir).ok();
    }
}
