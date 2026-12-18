//! Running what a run starts inside a container: the agent, the setup and the gates.
//!
//! Where the executor is asked to, each command of those is run as `docker run` of an image the
//! operator names, with the run's own work directory mounted at the same path and nothing else:
//! not the home directory, not the worker's files, not the device token. The container has the
//! environment variables the caller named, passed by name so that no value is in a command line,
//! runs as the user that started the executor, has no capabilities and cannot gain any, and has a
//! network that is a limited one: the operator's internal network, with a proxy that allows what
//! the run needs and nothing else, which the container is told of. Docker is the first.
//!
//! Git is not run in a container: it holds the credential that clones and pushes, which no agent
//! may.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

/// What a run's commands are contained in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spec {
    /// The image they run in. It holds the tools, and so the agent's own program.
    pub image: String,
    /// The Docker network they are on, which is internal: it reaches the proxy and nothing else.
    /// None only where the operator said the network is open.
    pub network: Option<String>,
    /// The address of the proxy that allows what the run needs, given to the tools.
    pub proxy: Option<String>,
    /// The only directory they can see.
    pub mount: PathBuf,
}

static SPEC: Mutex<Option<Spec>> = Mutex::new(None);
static STARTED: Mutex<Vec<String>> = Mutex::new(Vec::new());
static NUMBER: AtomicU64 = AtomicU64::new(0);
/// The network of the run's own database, which every command of the run is also put on while the
/// run has a database.
static DATABASE_NETWORK: Mutex<Option<String>> = Mutex::new(None);
/// The repository configuration as it was before a contained command could write to it.
static GIT_CONFIGS: Mutex<Vec<(PathBuf, Vec<u8>)>> = Mutex::new(Vec::new());

/// Contain what is started from here on, or, with none, nothing.
pub fn set(spec: Option<Spec>) {
    *SPEC
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = spec;
}

/// Whether what a run starts is contained, and so cannot run a program that is only on the host.
#[must_use]
pub fn active() -> bool {
    SPEC.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .is_some()
}

/// Whether a contained run's network is a limited one, which reaches the proxy and what it allows
/// and nothing else. False where the operator said the network is open, and where nothing is
/// contained.
#[must_use]
pub fn limited_network() -> bool {
    SPEC.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref()
        .is_some_and(|spec| spec.network.is_some())
}

/// The image the run's commands are contained in, where they are.
#[must_use]
pub fn image() -> Option<String> {
    SPEC.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref()
        .map(|spec| spec.image.clone())
}

/// Use `image` for what is contained from here on, where something is contained. The limits are
/// the spec's and are untouched: the image is the one thing a repository chooses.
pub fn use_image(image: &str) {
    if let Some(spec) = SPEC
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_mut()
    {
        image.clone_into(&mut spec.image);
    }
}

/// The label a base worker image carries, whose value is the release it was built from. An image
/// built `FROM` the base inherits it.
pub const BASE_LABEL: &str = "dev.hephaestium.worker-base";

/// What the image's label says, read with `docker image inspect` and, where the image is not on
/// the machine yet, after pulling it. None when the image has no such label.
///
/// # Errors
///
/// When the image cannot be inspected even after it is pulled, or `docker` cannot be started.
pub fn image_label(image: &str, label: &str) -> Result<Option<String>, String> {
    let inspect = || {
        let mut words: Vec<String> = vec!["/usr/bin/env".to_owned()];
        words.extend(client_environment());
        words.extend(
            [
                "docker",
                "image",
                "inspect",
                "--format",
                &format!("{{{{index .Config.Labels \"{label}\"}}}}"),
                image,
            ]
            .map(str::to_owned),
        );
        std::process::Command::new(&words[0])
            .args(&words[1..])
            .stdin(std::process::Stdio::null())
            .output()
            .map_err(|error| format!("docker could not be started: {error}"))
    };
    let mut output = inspect()?;
    if !output.status.success() {
        let mut words: Vec<String> = vec!["/usr/bin/env".to_owned()];
        words.extend(client_environment());
        words.extend(["docker", "pull", "--quiet", image].map(str::to_owned));
        let pulled = std::process::Command::new(&words[0])
            .args(&words[1..])
            .stdin(std::process::Stdio::null())
            .output()
            .map_err(|error| format!("docker could not be started: {error}"))?;
        if !pulled.status.success() {
            return Err(format!(
                "it is not on this machine and could not be pulled: {}",
                String::from_utf8_lossy(&pulled.stderr).trim()
            ));
        }
        output = inspect()?;
        if !output.status.success() {
            return Err(format!(
                "it could not be inspected: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
    }
    let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    Ok((!text.is_empty() && text != "<no value>").then_some(text))
}

/// The directory, inside the mount, that is the home of every contained command that is not given
/// one: the tools' home of the run, which the executor makes beside the workspaces.
pub const TOOL_HOME: &str = ".tool-home";

/// The temporary directory every contained command has, whatever the host's `TMPDIR` is.
const TMP: &str = "/tmp";

/// What the container's temporary directory is mounted with: executable, because build scripts,
/// compiler probes and `cmake` test programs run from it (docker's own default for a tmpfs is
/// `noexec`, which makes them fail with Permission denied), and no larger than 1 GiB. It is memory
/// while it is used and nothing when it is empty, so the limit is a ceiling and not a reservation:
/// well above what a build script or a probe writes, and low enough that three runs at once cannot
/// take a small Docker VM's memory.
pub(crate) const TMPFS: &str = "/tmp:exec,size=1g";

/// What a container cannot do, whatever it runs: it is the user that started the executor, has no
/// capabilities and cannot gain any, and has a temporary directory of its own.
pub(crate) fn limits() -> Vec<String> {
    [
        "--user",
        &format!(
            "{}:{}",
            rustix::process::getuid().as_raw(),
            rustix::process::getgid().as_raw()
        ),
        "--cap-drop",
        "ALL",
        "--security-opt",
        "no-new-privileges",
        "--tmpfs",
        TMPFS,
    ]
    .map(str::to_owned)
    .to_vec()
}

/// The network the container is on and the proxy it is told of.
fn network_flags(spec: &Spec) -> Vec<String> {
    let mut words = Vec::new();
    if let Some(network) = &spec.network {
        words.extend(["--network".to_owned(), network.clone()]);
    }
    if let Some(database) = database_network() {
        if spec.network.is_none() {
            // Where the network is open, the default one stays: a second one does not replace it.
            words.extend(["--network".to_owned(), "bridge".to_owned()]);
        }
        words.extend(["--network".to_owned(), database]);
    }
    if let Some(proxy) = &spec.proxy {
        for variable in ["HTTP_PROXY", "HTTPS_PROXY", "http_proxy", "https_proxy"] {
            words.extend(["-e".to_owned(), format!("{variable}={proxy}")]);
        }
        words.extend(["-e".to_owned(), "NO_PROXY=localhost,127.0.0.1".to_owned()]);
    }
    words
}

/// Put every command of the run on `network` as well, which is the run's own database's, or on no
/// network but the run's own from here on, with `None`.
pub fn use_database_network(network: Option<String>) {
    *DATABASE_NETWORK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = network;
}

/// The network of the run's own database, where it has one.
#[must_use]
pub fn database_network() -> Option<String> {
    DATABASE_NETWORK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

/// What a command run once in the container said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Probed {
    /// How it ended, or nothing where it did not start or was ended by a signal.
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

/// Run `command` once in a container of the run's image with the same limits and network the run's
/// commands have, and nothing mounted, and say what it printed. Used to ask the image about a
/// program the run depends on before the agent starts. Nothing where nothing is contained.
///
/// # Errors
///
/// When `docker` could not be started.
pub fn probe(command: &[&str]) -> Result<Option<Probed>, std::io::Error> {
    probe_with(command, &[])
}

/// As [`probe`], with the variables named by `environment` given to the command, by name, so that
/// no value is in a command line.
///
/// # Errors
///
/// When `docker` could not be started.
pub fn probe_with(
    command: &[&str],
    environment: &[(&str, &str)],
) -> Result<Option<Probed>, std::io::Error> {
    let spec = SPEC
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    let Some(spec) = spec else {
        return Ok(None);
    };
    let mut words: Vec<String> = vec!["/usr/bin/env".to_owned()];
    words.extend(client_environment());
    words.extend(["docker", "run", "--rm"].map(str::to_owned));
    words.extend(limits());
    words.extend(network_flags(&spec));
    for (name, _) in environment {
        words.extend(["-e".to_owned(), (*name).to_owned()]);
    }
    words.push(spec.image);
    words.extend(command.iter().map(|word| (*word).to_owned()));
    let output = std::process::Command::new(&words[0])
        .args(&words[1..])
        .envs(environment.iter().copied())
        .stdin(std::process::Stdio::null())
        .output()?;
    Ok(Some(Probed {
        code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }))
}

/// The CPU architecture the run's image says it is for (`arm64`, `amd64`), where it can be asked.
#[must_use]
pub fn image_architecture() -> Option<String> {
    let image = image()?;
    let mut words: Vec<String> = vec!["/usr/bin/env".to_owned()];
    words.extend(client_environment());
    words.extend(
        [
            "docker",
            "image",
            "inspect",
            "--format",
            "{{.Architecture}}",
            &image,
        ]
        .map(str::to_owned),
    );
    let output = std::process::Command::new(&words[0])
        .args(&words[1..])
        .stdin(std::process::Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (output.status.success() && !text.is_empty()).then_some(text)
}

/// The command to run in place of `command` so that it runs in the container, from `directory`,
/// with the variables named by `environment` (their values are in the environment `docker` is
/// started with, not in the command). The command itself when nothing is contained.
#[must_use]
pub fn wrap(command: &[String], directory: &Path, environment: &[(String, String)]) -> Vec<String> {
    wrap_named(command, directory, environment).0
}

/// As [`wrap`], and the name the container is given, which is none when nothing is contained.
#[must_use]
pub fn wrap_named(
    command: &[String],
    directory: &Path,
    environment: &[(String, String)],
) -> (Vec<String>, Option<String>) {
    let guard = SPEC
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(spec) = guard.as_ref() else {
        return (command.to_vec(), None);
    };
    let name = format!(
        "heph-{}-{}",
        std::process::id(),
        NUMBER.fetch_add(1, Ordering::SeqCst)
    );
    STARTED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push(name.clone());

    keep_git_config(directory);
    if !environment.iter().any(|(name, _)| name == "HOME") {
        // The home is made here, so that the first command to use it finds it.
        let _ = std::fs::create_dir_all(spec.mount.join(TOOL_HOME));
    }
    (
        command_line(spec, &name, command, directory, environment, false),
        Some(name),
    )
}

/// The words of `docker run` for one command, as [`wrap`] chooses them.
///
/// The command's `TMPDIR` is always the container's own `/tmp`: the host's (on macOS a path under
/// `/var/folders`) does not exist in the container and the run's user could not make it. Its
/// `HOME` is the one it names, or else the run's tool home inside the mount, and never the host's.
fn command_line(
    spec: &Spec,
    name: &str,
    command: &[String],
    directory: &Path,
    environment: &[(String, String)],
    terminal: bool,
) -> Vec<String> {
    let mount = spec.mount.display();
    // A command is started with only the environment it was given, which holds neither a search
    // path that finds `docker` nor the place its configuration and its daemon are named, so
    // the program is started through `env` with those, which are paths and secrets of nobody.
    let mut words: Vec<String> = vec!["/usr/bin/env".to_owned()];
    words.extend(client_environment());
    words.extend(
        [
            "docker",
            "run",
            "--rm",
            "--init",
            "--interactive",
            "--name",
            name,
        ]
        .iter()
        .map(|word| (*word).to_owned()),
    );
    if terminal {
        words.push("--tty".to_owned());
    }
    words.extend(limits());
    words.extend(
        [
            "--mount",
            &format!("type=bind,src={mount},dst={mount}"),
            "--workdir",
            &directory.display().to_string(),
        ]
        .iter()
        .map(|word| (*word).to_owned()),
    );
    words.extend(network_flags(spec));
    // By name: docker reads the value from its own environment, which is the one the command
    // was started with. The host's own search path and temporary directory are of no use in the
    // image.
    for (name, _) in environment {
        if name != "PATH" && name != "TMPDIR" {
            words.extend(["-e".to_owned(), name.clone()]);
        }
    }
    words.extend(["-e".to_owned(), format!("TMPDIR={TMP}")]);
    if !environment.iter().any(|(name, _)| name == "HOME") {
        words.extend(["-e".to_owned(), format!("HOME={mount}/{TOOL_HOME}")]);
    }
    words.push(spec.image.clone());
    words.extend(command.iter().cloned());
    words
}

/// The words of `docker run` for a person's session in `spec`'s container: exactly what
/// [`wrap`] chooses for a command of the run, with a terminal attached. The container is named
/// `name`, and is removed when the person leaves.
#[must_use]
pub fn attached_line(
    spec: &Spec,
    name: &str,
    command: &[String],
    directory: &Path,
    environment: &[(String, String)],
) -> Vec<String> {
    command_line(spec, name, command, directory, environment, true)
}

/// Why a `docker run` line is not one that holds a container to the limits every run has: it must
/// be removed when it ends, run as a user and not root, have no capabilities and be unable to gain
/// any, and be on a limited network unless the operator said the network is open.
///
/// # Errors
///
/// What the line lacks.
pub fn holds_limits(words: &[String], network_open: bool) -> Result<(), String> {
    let has = |pair: &[&str]| {
        words
            .windows(pair.len())
            .any(|window| window.iter().zip(pair).all(|(a, b)| a == b))
    };
    for (pair, lack) in [
        (&["--rm"][..], "is not removed when it ends"),
        (&["--cap-drop", "ALL"][..], "does not drop its capabilities"),
        (
            &["--security-opt", "no-new-privileges"][..],
            "can gain privileges",
        ),
    ] {
        if !has(pair) {
            return Err(format!("the container {lack}"));
        }
    }
    if !words.iter().any(|word| word == "--user") {
        return Err("the container does not run as the run's user".to_owned());
    }
    let limited = words.iter().any(|word| word == "--network")
        && has(&["-e", "NO_PROXY=localhost,127.0.0.1"]);
    if !network_open && !limited {
        return Err("the container's network is not limited".to_owned());
    }
    Ok(())
}

/// What the `docker` client needs that a command's own environment lacks: where to find the
/// program and its plugins, and where its configuration and its daemon are, as the executor was
/// given them. None of it is a secret.
pub(crate) fn client_environment() -> Vec<String> {
    let mut assignments = Vec::new();
    if let Ok(path) = std::env::var("PATH") {
        assignments.push(format!("PATH={path}"));
    }
    match std::env::var("DOCKER_CONFIG") {
        Ok(config) => assignments.push(format!("DOCKER_CONFIG={config}")),
        Err(_) => {
            if let Ok(home) = std::env::var("HOME") {
                assignments.push(format!("DOCKER_CONFIG={home}/.docker"));
            }
        }
    }
    for name in ["DOCKER_HOST", "DOCKER_CONTEXT"] {
        if let Ok(value) = std::env::var(name) {
            assignments.push(format!("{name}={value}"));
        }
    }
    assignments
}

/// A contained command can write anywhere in the mounted directory, including the repository's own
/// `.git`, whose config and hooks the host's git (which holds the credential that pushes) would
/// run and obey. So the config is kept as it was before the first command started, and put back,
/// and the hooks taken away, whenever a contained command ends.
fn keep_git_config(directory: &Path) {
    let Some(git) = directory
        .ancestors()
        .map(|d| d.join(".git"))
        .find(|g| g.is_dir())
    else {
        return;
    };
    let mut kept = GIT_CONFIGS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if kept.iter().all(|(known, _)| *known != git)
        && let Ok(bytes) = std::fs::read(git.join("config"))
    {
        kept.push((git, bytes));
    }
}

/// Put back what a contained command may have changed in the repository's git directory.
fn restore_git() {
    let kept = GIT_CONFIGS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    for (git, bytes) in kept.iter() {
        let _ = std::fs::write(git.join("config"), bytes);
        let _ = std::fs::remove_dir_all(git.join("hooks"));
        let _ = std::fs::remove_file(git.join("info/attributes"));
        let _ = std::fs::remove_file(git.join("config.worktree"));
    }
}

/// Runs what starts a contained command, and when it ends, however it ended (a failure, an early
/// return or a panic included), removes what the command left running and puts back what it may
/// have changed, before anything of the host's reads the workspace.
pub fn contained<T>(run: impl FnOnce() -> T) -> T {
    struct Finishing;
    impl Drop for Finishing {
        fn drop(&mut self) {
            finished();
        }
    }
    let _finishing = Finishing;
    run()
}

/// What to do when a contained command has ended, however it ended: remove what it left running
/// and put back what it may have changed.
pub fn finished() {
    remove_started();
    restore_git();
}

/// Remove every container this process started, which a command that was killed may have left.
fn remove_started() {
    let names: Vec<String> = std::mem::take(
        &mut *STARTED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
    );
    for name in names {
        let _ = std::process::Command::new("docker")
            .args(["rm", "-f", &name])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> Spec {
        Spec {
            image: "an-image:1".to_owned(),
            network: None,
            proxy: None,
            mount: PathBuf::from("/work"),
        }
    }

    fn line(environment: &[(&str, &str)]) -> Vec<String> {
        let environment: Vec<(String, String)> = environment
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect();
        command_line(
            &spec(),
            "heph-test",
            &["true".to_owned()],
            Path::new("/work/run-1"),
            &environment,
            false,
        )
    }

    fn limited_spec() -> Spec {
        Spec {
            network: Some("heph-run".to_owned()),
            proxy: Some("http://allowlist:3128".to_owned()),
            ..spec()
        }
    }

    fn attached(spec: &Spec) -> Vec<String> {
        attached_line(
            spec,
            "heph-attach-1",
            &["claude".to_owned()],
            Path::new("/work/run-1"),
            &[],
        )
    }

    #[test]
    fn a_persons_session_has_the_runs_own_flags_and_a_terminal_and_nothing_else() {
        let spec = limited_spec();
        let run = command_line(
            &spec,
            "heph-attach-1",
            &["claude".to_owned()],
            Path::new("/work/run-1"),
            &[],
            false,
        );
        let mut person = attached(&spec);

        let at = person
            .iter()
            .position(|word| word == "--tty")
            .expect("a terminal");
        person.remove(at);

        assert_eq!(person, run);
    }

    #[test]
    fn a_line_that_holds_the_runs_limits_is_accepted() {
        assert_eq!(holds_limits(&attached(&limited_spec()), false), Ok(()));
    }

    #[test]
    fn a_line_without_a_limit_is_refused() {
        let words = attached(&limited_spec());
        let user = format!(
            "{}:{}",
            rustix::process::getuid().as_raw(),
            rustix::process::getgid().as_raw()
        );
        let without = |pair: &[&str]| {
            let at = words
                .windows(pair.len())
                .position(|w| w.iter().zip(pair).all(|(a, b)| a == b))
                .expect("the pair is there");
            let mut words = words.clone();
            words.drain(at..at + pair.len());
            words
        };

        for (pair, lack) in [
            (&["--rm"][..], "removed"),
            (&["--cap-drop", "ALL"][..], "capabilities"),
            (&["--security-opt", "no-new-privileges"][..], "privileges"),
            (&["--user", user.as_str()][..], "user"),
            (&["--network", "heph-run"][..], "network"),
        ] {
            let error = holds_limits(&without(pair), false).expect_err("a violation");
            assert!(error.contains(lack), "{pair:?}: {error}");
        }
        assert!(
            holds_limits(&attached(&spec()), false).is_err(),
            "no network"
        );
        assert_eq!(
            holds_limits(&attached(&spec()), true),
            Ok(()),
            "said to be open"
        );
    }

    fn given(words: &[String]) -> Vec<&str> {
        words
            .windows(2)
            .filter(|pair| pair[0] == "-e")
            .map(|pair| pair[1].as_str())
            .collect()
    }

    #[test]
    fn a_hosts_temporary_directory_never_reaches_the_container() {
        let words = line(&[
            ("TMPDIR", "/var/folders/zz/T/"),
            ("HOME", "/work/.tool-home"),
        ]);

        let given = given(&words);
        assert!(given.contains(&"TMPDIR=/tmp"), "{given:?}");
        assert!(
            given.iter().all(|word| !word.contains("/var/folders")),
            "{given:?}"
        );
        assert!(!given.contains(&"TMPDIR"), "named from the host: {given:?}");
    }

    #[test]
    fn a_command_with_no_temporary_directory_of_its_own_gets_the_containers() {
        assert!(given(&line(&[])).contains(&"TMPDIR=/tmp"));
    }

    #[test]
    fn a_command_that_names_no_home_gets_the_tool_home_inside_the_mount() {
        let words = line(&[("CARGO_REGISTRY_TOKEN", "x")]);

        let given = given(&words);
        assert!(given.contains(&"HOME=/work/.tool-home"), "{given:?}");
        assert!(given.contains(&"CARGO_REGISTRY_TOKEN"), "{given:?}");
    }

    #[test]
    fn a_home_a_command_names_is_the_one_it_has() {
        let words = line(&[("HOME", "/work/.tool-home")]);

        let given = given(&words);
        assert!(given.contains(&"HOME"), "{given:?}");
        assert!(
            given.iter().all(|word| !word.starts_with("HOME=")),
            "{given:?}"
        );
    }

    #[test]
    fn the_temporary_directory_allows_execution_and_has_a_limit() {
        let words = line(&[]);

        let at = words
            .iter()
            .position(|word| word == "--tmpfs")
            .expect("a tmpfs");
        assert_eq!(words[at + 1], "/tmp:exec,size=1g");
    }
}
