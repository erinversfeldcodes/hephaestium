//! `heph attach WORKLOAD`: a person talks to the agent of a run that is blocked or has ended, in
//! a container of the run's own image, with the run's own limits, and with the run's workspace
//! and the runtime's session store mounted as they were.
//!
//! It runs on the machine that holds the run, reads the run's directory, and opens no port. What
//! a session may do is what the agent could: the same image, user, capabilities, network and
//! command check, the same settings file with `--setting-sources user`, and the one credential
//! the agent had for the model. It is never given the token that pushes, so the person's pushes
//! go through the same path as the agent's, which is the runtime's own, after the check on
//! every command.
//!
//! What the person did is appended to `interactive-sessions.jsonl` in the run's directory: a
//! line when the session started and a line when it ended, each marking the turns as a person's.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use crate::container::{self, Spec};
use crate::layout;
use crate::link::Client;
use crate::run;
use crate::run_lock::{self, Held};
use crate::session_report;
use crate::worker;
use crate::workspaces;

/// The file in a run's directory that says what person sat in the run, and when.
pub const SESSIONS_FILE: &str = "interactive-sessions.jsonl";

/// The file in a run's directory that says which container the run's commands were in.
pub const CONTAINER_FILE: &str = "container.json";

/// What a runtime's own store of the run's session is named beside the workspace, after it.
const STORE_SUFFIX: &str = ".claude-config";

/// Where the image holds the command check the agent's settings name.
const CHECK_IN_IMAGE: &str = "/usr/local/bin/heph-hook";

/// The variable the model credential the agent had is read from.
const TOKEN: &str = "CLAUDE_CODE_OAUTH_TOKEN";

const USAGE: &str =
    "heph: attach RUN [--runs-dir PATH] [--github-login LOGIN] [--control-plane URL]
  RUN is the run's workload id, or its directory. With --control-plane (and the device token the
  worker uses) the session is reported to it when you leave; without, the worker reports it later.
";

/// What `attach` was asked to do.
struct Request {
    reference: String,
    runs_dir: Option<PathBuf>,
    github_login: Option<String>,
    control_plane: Option<String>,
}

impl Request {
    fn parse(arguments: &[&str]) -> Option<Self> {
        let mut reference = None;
        let mut runs_dir = None;
        let mut github_login = None;
        let mut control_plane = None;
        let mut rest = arguments.iter();
        while let Some(argument) = rest.next() {
            match *argument {
                "--runs-dir" => runs_dir = Some(PathBuf::from(*rest.next()?)),
                "--github-login" => github_login = Some((*rest.next()?).to_owned()),
                "--control-plane" => control_plane = Some((*rest.next()?).to_owned()),
                flag if flag.starts_with("--") => return None,
                positional if reference.is_none() => reference = Some(positional.to_owned()),
                _ => return None,
            }
        }
        Some(Self {
            reference: reference?,
            runs_dir,
            github_login,
            control_plane,
        })
    }
}

/// What starts a session, once every refusal has been passed.
struct Sitting {
    directory: PathBuf,
    id: String,
    runtime: String,
    session_id: String,
    name: String,
    words: Vec<String>,
    token: String,
    /// Held while the person is in: the run is live for a worker's sweep and for another attach.
    _held: Held,
}

/// `heph attach`, given the arguments after `attach`.
#[must_use]
pub fn main(arguments: &[&str]) -> ExitCode {
    let Some(request) = Request::parse(arguments) else {
        eprint!("{USAGE}");
        return ExitCode::from(2);
    };
    let session = match run::runs_dir(request.runs_dir.as_deref())
        .and_then(|runs| prepare(&request, &runs, &|name| run::environment(name)))
    {
        Ok(session) => session,
        Err(why) => {
            eprintln!("heph: attach: {why}");
            return ExitCode::from(3);
        }
    };
    let sat = sit_in(&session, &request);
    // Told whether or not the session ended well: the person was in either way. A report that
    // cannot be made leaves the file for the worker's sweep, and never changes how this ends.
    tell_the_control_plane(&session, &request);
    match sat {
        Ok(Some(code)) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
        Ok(None) => ExitCode::from(1),
        Err(why) => {
            eprintln!("heph: attach: {why}");
            ExitCode::from(3)
        }
    }
}

/// Report the session to the control plane, if one was named, or say where it is kept.
fn tell_the_control_plane(session: &Sitting, request: &Request) {
    let kept = session.directory.join(SESSIONS_FILE);
    let Some(address) = request.control_plane.as_deref() else {
        eprintln!(
            "heph: attach: not reported to a control plane (none was named with --control-plane): it is in {}, and a worker on this machine reports it",
            kept.display()
        );
        return;
    };
    let told = worker::token()
        .and_then(|token| Client::new(address, token))
        .and_then(|client| {
            session_report::report_run_with_tries(&client, &session.id, &session.directory)
                .map_err(|failure| failure.to_string())
        });
    if let Err(why) = told {
        eprintln!(
            "heph: attach: not reported to the control plane ({why}): it is kept in {}, and a worker on this machine reports it later",
            kept.display()
        );
    }
}

/// Find the run, refuse it for what it is not, and make the session's command.
fn prepare(
    request: &Request,
    runs: &Path,
    lookup: &dyn Fn(&str) -> Option<String>,
) -> Result<Sitting, String> {
    let directory = run::run_named(&request.reference, runs)
        .ok_or_else(|| format!("there is no run {} on this machine", request.reference))?;
    let id = directory
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(layout::parts)
        .map(|(_, id)| id.to_owned())
        .ok_or_else(|| format!("{} is not a run's directory", directory.display()))?;
    // A run is live while its lock is held or a process works under it, as a worker's sweep
    // reckons it, and then the person is not let in beside it. The lock is held on from here to
    // the end of the session, so a second attach and a sweep see this run as in use.
    if workspaces::in_use(&directory) {
        return Err(format!(
            "run {id} is live: a process holds it, so wait until it ends, or until the person in it leaves"
        ));
    }
    let held = run_lock::hold(&directory).map_err(|why| format!("run {id} is live: {why}"))?;

    let record: Value = std::fs::read_to_string(directory.join("record.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .ok_or_else(|| {
            format!("run {id} has no record, so it did not end or its record cannot be read")
        })?;
    let runtime = record["agentSession"]["runtime"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let session_id = record["agentSession"]["sessionId"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    if runtime.is_empty() || session_id.is_empty() {
        return Err(format!(
            "run {id} records no agent session (its record says \"not recorded\"), so there is nothing to resume"
        ));
    }
    if runtime != "claude_code" {
        return Err(format!(
            "the agent of run {id} is {runtime}, and resuming {runtime} is not supported yet: only claude_code is"
        ));
    }

    let work = directory.join("work");
    let workspace = work.join(&id);
    if std::fs::symlink_metadata(&workspace).is_err() {
        return Err(format!(
            "run {id}: its workspace was removed ({} is not there): a run that completed removes it as it ends, and one that did not keeps it for a window",
            workspace.display()
        ));
    }
    let store = work.join(format!("{id}{STORE_SUFFIX}"));
    if !store.is_dir() {
        return Err(format!(
            "run {id}: its session store is missing ({} is not there), so the session cannot be resumed",
            store.display()
        ));
    }
    let settings = store.join("settings.json");
    if !has_command_check(&settings) {
        return Err(format!(
            "run {id}: {} holds no command check, so a session would run without the check the agent had",
            settings.display()
        ));
    }
    let (spec, open_network) = recorded_container(&directory, &id, &work)?;

    let token = token(lookup).ok_or_else(|| {
        format!("no {TOKEN}: set {TOKEN}, or {TOKEN}_FILE to a file only you can read, or put the token in ~/.config/hephaestium/claude-token (mode 600), as for the run")
    })?;
    let name = format!("heph-attach-{id}-{}", std::process::id());
    let command: Vec<String> = [
        "env".to_owned(),
        format!("CLAUDE_CONFIG_DIR={}", store.display()),
        "claude".to_owned(),
        "--resume".to_owned(),
        session_id.clone(),
        "--settings".to_owned(),
        settings.display().to_string(),
        // Only the run's own settings are read, as for the agent.
        "--setting-sources".to_owned(),
        "user".to_owned(),
    ]
    .to_vec();
    let words = container::attached_line(
        &spec,
        &name,
        &command,
        &workspace,
        &[(TOKEN.to_owned(), String::new())],
    );
    container::holds_limits(&words, open_network)
        .map_err(|why| format!("run {id}: {why}, so no session was started"))?;
    Ok(Sitting {
        directory,
        id,
        runtime,
        session_id,
        name,
        words,
        token,
        _held: held,
    })
}

/// Whether the run's settings file holds a command check before the calls of a tool, as the
/// executor writes it.
fn has_command_check(settings: &Path) -> bool {
    let Some(settings) = std::fs::read_to_string(settings)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
    else {
        return false;
    };
    settings["hooks"]["PreToolUse"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|entry| entry["hooks"].as_array().into_iter().flatten())
        .any(|hook| {
            hook["type"] == "command"
                && hook["command"]
                    .as_str()
                    .is_some_and(|command| command.contains(CHECK_IN_IMAGE))
        })
}

/// The container the run's commands were in, as the executor wrote it down when the run started.
fn recorded_container(directory: &Path, id: &str, work: &Path) -> Result<(Spec, bool), String> {
    let recorded: Value = std::fs::read_to_string(directory.join(CONTAINER_FILE))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .filter(|recorded: &Value| recorded["image"].as_str().is_some_and(|i| !i.is_empty()))
        .ok_or_else(|| {
            format!(
                "run {id} records no container ({CONTAINER_FILE} is not there), so it did not run in one, or ran before it was kept: a session is started only in the run's own"
            )
        })?;
    let text = |key: &str| {
        recorded[key]
            .as_str()
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
    };
    let spec = Spec {
        image: text("image").unwrap_or_default(),
        network: text("network"),
        proxy: text("proxy"),
        mount: work.to_path_buf(),
    };
    let open = recorded["openNetwork"].as_bool().unwrap_or(false);
    if (spec.network.is_none() || spec.proxy.is_none()) && !open {
        return Err(format!(
            "run {id}: the run's network was not limited and it was not said to be open, so a session is not given one"
        ));
    }
    Ok((spec, open))
}

/// The credential the agent had for the model: the variable, else the file the `_FILE` variable
/// names, else the file the run looks in. Never the token that pushes.
fn token(lookup: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    let from_file = |path: &Path| std::fs::read_to_string(path).ok();
    lookup(TOKEN)
        .or_else(|| lookup(&format!("{TOKEN}_FILE")).and_then(|f| from_file(Path::new(&f))))
        .or_else(|| from_file(&run::config_dir()?.join("claude-token")))
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
}

/// Start the container, wait for the person to leave, and write down what happened. The exit of
/// the container's command, where there was one.
fn sit_in(session: &Sitting, request: &Request) -> Result<Option<i32>, String> {
    let who = json!({
        "user": os_user(),
        "githubLogin": request.github_login,
        "turnsBy": "person",
        "runtime": session.runtime,
        "sessionId": session.session_id,
        "container": session.name,
        "process": std::process::id(),
    });
    let mut started = who.clone();
    started["event"] = json!("started");
    started["at"] = json!(rfc3339(SystemTime::now()));
    note(&session.directory, &started)?;
    eprintln!(
        "heph: attach: run {}: resuming session {} in {} with the run's own limits; a push goes through the same checks as the agent's, and this session has no token that pushes. Leave to end it.",
        session.id, session.session_id, session.name
    );

    let began = Instant::now();
    // Only what the container needs is passed on: the agent's credential for the model, which
    // docker reads by name, and nothing of this account's environment.
    let status = Command::new(&session.words[0])
        .args(&session.words[1..])
        .env_clear()
        .env(TOKEN, &session.token)
        .status();
    let code = status
        .as_ref()
        .ok()
        .and_then(std::process::ExitStatus::code);

    let mut ended = who;
    ended["event"] = json!("ended");
    ended["startedAt"] = started["at"].clone();
    ended["at"] = json!(rfc3339(SystemTime::now()));
    ended["seconds"] = json!(began.elapsed().as_secs());
    ended["exitCode"] = json!(code);
    if let Err(error) = &status {
        ended["error"] = json!(error.to_string());
    }
    note(&session.directory, &ended)?;
    status
        .map(|_| code)
        .map_err(|error| format!("could not start docker: {error}"))
}

/// Append a line to the run's file of sessions.
fn note(directory: &Path, entry: &Value) -> Result<(), String> {
    let path = directory.join(SESSIONS_FILE);
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|error| format!("could not open {}: {error}", path.display()))?;
    writeln!(file, "{entry}")
        .map_err(|error| format!("could not write {}: {error}", path.display()))
}

/// The operating system's name for whoever started this, or their number.
fn os_user() -> String {
    run::environment("USER")
        .or_else(|| run::environment("LOGNAME"))
        .unwrap_or_else(|| rustix::process::getuid().as_raw().to_string())
}

/// A time as RFC 3339 in UTC, to the second.
fn rfc3339(time: SystemTime) -> String {
    let seconds = time
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let day = i64::try_from(seconds / 86_400).unwrap_or(0);
    let rest = seconds % 86_400;
    format!(
        "{}T{:02}:{:02}:{:02}Z",
        crate::civil::date_of_day(day),
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_is_written_in_utc_to_the_second() {
        let time = UNIX_EPOCH + std::time::Duration::from_hours(500_000);
        assert_eq!(rfc3339(time), "2027-01-15T08:00:00Z");
    }

    #[test]
    fn the_arguments_are_a_run_and_two_options() {
        let request = Request::parse(&["abc", "--runs-dir", "/r", "--github-login", "me"])
            .expect("arguments");
        assert_eq!(request.reference, "abc");
        assert_eq!(request.github_login.as_deref(), Some("me"));
        assert!(Request::parse(&[]).is_none());
        assert!(Request::parse(&["a", "b"]).is_none());
        assert!(Request::parse(&["a", "--other"]).is_none());
    }
}
