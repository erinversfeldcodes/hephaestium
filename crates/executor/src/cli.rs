//! The command line: `executor run`.

use std::path::PathBuf;
use std::time::Duration;

pub const USAGE: &str = "\
Usage: executor run --workload FILE --work-dir DIR --record FILE
                    (--transcript FILE | --agent-command JSON [--agent-env NAME]...)
                    [--source PATH_OR_URL] [--heartbeat-seconds N] [--deliver] [--gh PROGRAM]
                    [--require-container]

Runs one workload. Events are written to standard output, one JSON object to a
line; diagnostics go to standard error. Exits 0 if the workload ran to an
outcome, whatever it was, 1 if it could not be run, and 2 on a usage error.

  --workload FILE     the workload, in the Protobuf JSON mapping
  --work-dir DIR      where the workload's workspace is made, as DIR/<id>
  --record FILE       where the run record is written
  --source SOURCE     where to clone from [default: https://github.com/OWNER/NAME.git]
  --transcript FILE   a recorded transcript to play in place of an agent
                      (development only)
  --agent-command JSON  a command to run as the agent, as a JSON array of
                      strings, whose standard output is events (development
                      only)
  --agent-env NAME    a variable the agent may have, if the executor has it;
                      repeatable. The agent has no others.
  --deliver           when the gates pass, commit the agent's work, push a
                      branch and open the pull request. Needs HEPH_GITHUB_TOKEN,
                      or HEPH_GITHUB_TOKEN_FILE naming a file only you can read;
                      only this step ever holds it.
  --continue-patch FILE --continued-attempt ID  start from the change an earlier attempt
                      left, applied to the clone as a patch
  --continue-own      go on from the change an earlier run of this workload left in its
                      own checkout under --work-dir, which is then cleared
  --container IMAGE   run the agent, the setup and the gates in a Docker container of this
                      image, with only the work directory mounted [env HEPH_CONTAINER]
  --container-network NAME --container-proxy URL
                      the internal Docker network the container is on, and the proxy on it that
                      allows what the run needs: both, or --container-open-network
                      [env HEPH_CONTAINER_NETWORK, HEPH_CONTAINER_PROXY]
  --container-open-network  say that the container's network is not limited
  --require-container  fail a run before its agent starts when no container image is set:
                      what `heph worker` gives the executor unless it was started with
                      --uncontained
  --gh PROGRAM        the GitHub command-line tool to use [default: gh]
  --heartbeat-seconds N  how often a heartbeat is written while the agent runs
                      [default: 30]
";

/// What `run` was asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    pub workload: PathBuf,
    pub work_dir: PathBuf,
    pub record: PathBuf,
    pub source: Option<String>,
    pub transcript: Option<PathBuf>,
    pub agent_command: Option<Vec<String>>,
    pub agent_env: Vec<String>,
    pub heartbeat: Duration,
    pub deliver: bool,
    /// Deliver what the workload's workspace already holds, running no agent.
    pub resume_delivery: bool,
    pub gh: String,
    /// A patch of the change an earlier attempt left, and that attempt's workload id, to apply
    /// to the fresh clone.
    pub continue_from: Option<(PathBuf, String)>,
    /// Go on from what an earlier run of this workload left in its own checkout, beside
    /// `--work-dir`, which is cleared once its change is taken.
    pub continue_own: bool,
    /// Where the agent, the setup and the gates run, when it is a container.
    pub container: Container,
}

/// What the run's commands are contained in, when they are.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Container {
    /// The image they run in; none means they are not contained.
    pub image: Option<String>,
    /// The internal Docker network, and the proxy on it that allows what the run needs.
    pub network: Option<String>,
    pub proxy: Option<String>,
    /// Said by the operator: the network is not limited.
    pub open: bool,
    /// Run no agent unless there is an image to run it in.
    pub required: bool,
}

impl Container {
    /// What the environment says, which the flags then override.
    fn from_environment() -> Self {
        let named = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
        Self {
            image: named("HEPH_CONTAINER"),
            network: named("HEPH_CONTAINER_NETWORK"),
            proxy: named("HEPH_CONTAINER_PROXY"),
            open: false,
            required: false,
        }
    }
}

/// How often a heartbeat is written when nothing says otherwise.
pub const DEFAULT_HEARTBEAT: Duration = Duration::from_secs(30);

/// Read the arguments after the program name.
///
/// # Errors
///
/// Returns what is wrong with them, to be printed with the usage.
pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Options, String> {
    let mut args = args.into_iter();
    match args.next().as_deref() {
        Some("run") => {}
        Some(other) => return Err(format!("unknown command: {other}")),
        None => return Err("a command is required".to_owned()),
    }

    let mut workload = None;
    let mut work_dir = None;
    let mut record = None;
    let mut source = None;
    let mut transcript = None;
    let mut agent_command = None;
    let mut agent_env = Vec::new();
    let mut heartbeat = DEFAULT_HEARTBEAT;
    let mut deliver = false;
    let mut resume_delivery = false;
    let mut continue_own = false;
    let mut container = Container::from_environment();
    let mut gh = "gh".to_owned();
    let mut continue_patch = None;
    let mut continued_attempt = None;
    while let Some(option) = args.next() {
        let mut value = |name: &str| args.next().ok_or_else(|| format!("{name} needs a value"));
        match option.as_str() {
            "--workload" => workload = Some(PathBuf::from(value("--workload")?)),
            "--work-dir" => work_dir = Some(PathBuf::from(value("--work-dir")?)),
            "--record" => record = Some(PathBuf::from(value("--record")?)),
            "--source" => source = Some(value("--source")?),
            "--transcript" => transcript = Some(PathBuf::from(value("--transcript")?)),
            "--agent-command" => {
                let text = value("--agent-command")?;
                let command: Vec<String> = serde_json::from_str(&text).map_err(|error| {
                    format!("--agent-command is not a JSON array of strings: {error}")
                })?;
                if command.is_empty() {
                    return Err("--agent-command is an empty command".to_owned());
                }
                agent_command = Some(command);
            }
            "--deliver" => deliver = true,
            "--resume-delivery" => resume_delivery = true,
            "--continue-own" => continue_own = true,
            "--container" => container.image = Some(value("--container")?),
            "--container-network" => container.network = Some(value("--container-network")?),
            "--container-proxy" => container.proxy = Some(value("--container-proxy")?),
            "--container-open-network" => container.open = true,
            "--require-container" => container.required = true,
            "--gh" => gh = value("--gh")?,
            "--continue-patch" => continue_patch = Some(PathBuf::from(value("--continue-patch")?)),
            "--continued-attempt" => continued_attempt = Some(value("--continued-attempt")?),
            "--agent-env" => agent_env.push(value("--agent-env")?),
            "--heartbeat-seconds" => {
                let text = value("--heartbeat-seconds")?;
                let seconds: u64 = text
                    .parse()
                    .ok()
                    .filter(|seconds| *seconds > 0)
                    .ok_or("--heartbeat-seconds is a whole number of seconds, at least 1")?;
                heartbeat = Duration::from_secs(seconds);
            }
            other => return Err(format!("unknown option: {other}")),
        }
    }

    if transcript.is_some() && agent_command.is_some() {
        return Err(
            "--transcript and --agent-command are two ways to say the same thing".to_owned(),
        );
    }

    Ok(Options {
        workload: workload.ok_or("--workload is required")?,
        work_dir: work_dir.ok_or("--work-dir is required")?,
        record: record.ok_or("--record is required")?,
        source,
        transcript,
        agent_command,
        agent_env,
        heartbeat,
        deliver: deliver || resume_delivery,
        resume_delivery,
        continue_own,
        container,
        gh,
        continue_from: match (continue_patch, continued_attempt) {
            (Some(patch), Some(attempt)) => Some((patch, attempt)),
            (None, None) => None,
            _ => {
                return Err(
                    "--continue-patch and --continued-attempt are given together".to_owned(),
                );
            }
        },
    })
}
