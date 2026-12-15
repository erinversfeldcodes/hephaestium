//! A contained run's database: PostgreSQL started for the run, from the run's own image, in a
//! container of its own on a network that only this run's containers share, and removed with the
//! run.
//!
//! The host's run database (see [`crate::run_database`]) is an address on the host, which from
//! inside a container is the container's own loopback. Reaching it would take a path from the
//! container to the host, which the limited network exists to deny. So a contained run is given a
//! server of its own instead, in the image the repository owns, under the limits every contained
//! command has: the run's user, no capabilities, no new privileges, a capped temporary directory
//! that holds the data, and a network with no route out. The run's commands are put on that
//! network as well as on the limited one, so they reach the server by its name and nothing else
//! can: not another run, not the host, not the internet.
//!
//! One container per command cannot hold a server for the next, so the server is a container of
//! its own, started once for the run and removed when the run ends. A run that was killed leaves
//! it behind with its labels, and the worker's sweep removes it.

use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::{container, random};

/// The label that names the runs directory a database belongs to, so that a sweep removes only
/// what its own worker started.
pub const OWNER_LABEL: &str = "dev.hephaestium.run-database";

/// The label that names the run it belongs to.
pub const RUN_LABEL: &str = "dev.hephaestium.run-database-run";

/// What the container and the network of a run's database are named, followed by the run's name.
const PREFIX: &str = "heph-db-";

/// The role the run connects as, and the database it owns. The role may make databases, which the
/// tests that make one of their own need, and is not a superuser.
const ROLE: &str = "run";
const DATABASE: &str = "app";

/// The port the server listens on, on its own network.
const PORT: u16 = 5432;

/// The variable the password is given to the container in, by name.
const PASSWORD_VARIABLE: &str = "HEPH_DB_PASSWORD";

/// The variable a command that connects is given its address in, by name.
const URL_VARIABLE: &str = "HEPH_DB_URL";

/// How long the server has to answer once it is started: it makes its files in memory and takes a
/// few seconds, so a minute and a half is one that is not coming.
const READY_WITHIN: Duration = Duration::from_secs(90);

/// How often the server is asked while it starts.
const READY_POLL: Duration = Duration::from_millis(500);

/// What proves an image holds a server and the program that makes its files.
const HAS_POSTGRES: &str = "ls /usr/lib/postgresql/*/bin/postgres /usr/lib/postgresql/*/bin/initdb /usr/lib/postgresql/*/bin/psql";

/// What the container does: make a cluster in its own temporary directory as the run's user (whose
/// number has no entry in the image's password file, which `initdb` needs, so the image's
/// `libnss-wrapper` is given one), make the run's role and database over the socket that only the
/// container can reach, and then serve them on the network. Only the run's role may connect over
/// the network, with the password it was given by name.
const SERVE: &str = r#"set -eu
bin=$(ls -d /usr/lib/postgresql/*/bin | sort -V | tail -n 1)
PATH="$bin:$PATH"
export PATH
printf 'run:x:%s:%s::/tmp:/bin/sh\n' "$(id -u)" "$(id -g)" > /tmp/passwd
printf 'run:x:%s:\n' "$(id -g)" > /tmp/group
LD_PRELOAD=libnss_wrapper.so NSS_WRAPPER_PASSWD=/tmp/passwd NSS_WRAPPER_GROUP=/tmp/group
export LD_PRELOAD NSS_WRAPPER_PASSWD NSS_WRAPPER_GROUP
initdb -D /tmp/pg -U admin -E UTF8 --no-sync --auth-local=trust --auth-host=reject > /dev/null
printf 'local all admin trust\nhost all run 0.0.0.0/0 scram-sha-256\nhost all run ::/0 scram-sha-256\n' > /tmp/pg/pg_hba.conf
pg_ctl -D /tmp/pg -w -s -o '-k /tmp -c listen_addresses=' start
psql -h /tmp -U admin -d postgres -v ON_ERROR_STOP=1 -q <<'SQL'
\getenv pw HEPH_DB_PASSWORD
create role run login createdb password :'pw';
create database app owner run;
SQL
pg_ctl -D /tmp/pg -w -s stop -m fast
exec postgres -D /tmp/pg -k /tmp -c listen_addresses='*' -c fsync=off -c synchronous_commit=off -c full_page_writes=off
"#;

/// What a command that connects runs: `psql` from where the image keeps it, to the address in
/// [`URL_VARIABLE`].
const CONNECT: &str = r#"bin=$(ls -d /usr/lib/postgresql/*/bin 2>/dev/null | sort -V | tail -n 1)
PATH="$bin:$PATH"
export PATH
exec psql "$HEPH_DB_URL" -v ON_ERROR_STOP=1 -Atc 'select 1'
"#;

/// Why a contained run has no database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Without {
    /// The image holds no PostgreSQL.
    NoPostgres,
    /// It could not be started, or could not be reached once it was.
    Failed(String),
}

impl std::fmt::Display for Without {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoPostgres => f.write_str("the image holds no PostgreSQL"),
            Self::Failed(why) => f.write_str(why),
        }
    }
}

/// What a run holds while it has a database.
struct Running {
    name: String,
    url: String,
}

static CURRENT: Mutex<Option<Running>> = Mutex::new(None);
static ABSENCE: Mutex<Option<String>> = Mutex::new(None);

/// What the container and the network of `run`'s database are named. A run is named by what
/// [`crate::run_database::run_name`] makes of its id, which holds only what a name may.
fn name_of(run: &str) -> String {
    let safe: String = run
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("{PREFIX}{safe}")
}

/// The label the sweep of the runs directory `runs` looks for.
#[must_use]
pub fn owner_of(runs: &std::path::Path) -> String {
    runs.display().to_string()
}

/// The words that run `docker` with `arguments`, as the run's commands run it.
fn docker(arguments: &[String]) -> Command {
    let mut words: Vec<String> = vec!["/usr/bin/env".to_owned()];
    words.extend(container::client_environment());
    words.push("docker".to_owned());
    words.extend(arguments.iter().cloned());
    let mut command = Command::new(&words[0]);
    command.args(&words[1..]).stdin(Stdio::null());
    command
}

fn words(arguments: &[&str]) -> Vec<String> {
    arguments.iter().map(|word| (*word).to_owned()).collect()
}

/// Run `docker` and say what it printed, or why it did not end well.
fn said(arguments: &[String]) -> Result<String, String> {
    let output = docker(arguments)
        .output()
        .map_err(|error| format!("docker could not be started: {error}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
    }
}

/// The words of `docker run` that start the database of `run`, from `image`: the run's limits
/// (the same user, no capabilities, no new privileges, the capped temporary directory the data is
/// kept in), a network that is its own and no other, and the password given by name.
#[must_use]
pub fn sidecar_line(run: &str, owner: &str, image: &str) -> Vec<String> {
    let name = name_of(run);
    let mut line = words(&["docker", "run", "--detach", "--init", "--name", &name]);
    line.extend([
        "--label".to_owned(),
        format!("{OWNER_LABEL}={owner}"),
        "--label".to_owned(),
        format!("{RUN_LABEL}={run}"),
    ]);
    line.extend(container::limits());
    line.extend(["--network".to_owned(), name]);
    line.extend(["-e".to_owned(), PASSWORD_VARIABLE.to_owned()]);
    line.push(image.to_owned());
    line.extend(words(&["sh", "-c", SERVE]));
    line
}

/// The words of `docker network create` for the network of `run`'s database: internal, so that it
/// has no route to the host or beyond, and labelled for the sweep.
fn network_line(run: &str, owner: &str) -> Vec<String> {
    let name = name_of(run);
    let mut line = words(&[
        "docker",
        "network",
        "create",
        "--internal",
        "--driver",
        "bridge",
    ]);
    line.extend([
        "--label".to_owned(),
        format!("{OWNER_LABEL}={owner}"),
        "--label".to_owned(),
        format!("{RUN_LABEL}={run}"),
    ]);
    line.push(name);
    line
}

/// What the line that starts a database must not hold, whatever else it has.
const WIDENING: [&str; 21] = [
    "--privileged",
    "--cap-add",
    "--publish",
    "--publish-all",
    "-p",
    "-P",
    "--mount",
    "--volume",
    "-v",
    "--volumes-from",
    "--pid",
    "--ipc",
    "--uts",
    "--userns",
    "--device",
    "--add-host",
    "--sysctl",
    "--cgroupns",
    "--link",
    "--dns",
    "--expose",
];

/// Why a line that starts a database holds a limit less than every contained run has.
///
/// It must run as the run's user and not as root, drop every capability and gain none, keep its
/// data in the capped temporary directory, be on exactly one network and that the run's own (never
/// the limited network, the host's or the default), publish no port, mount nothing, and be given
/// its password by name and not by value.
///
/// # Errors
///
/// What it lacks or adds.
pub fn holds_limits(line: &[String]) -> Result<(), String> {
    let has = |pair: &[&str]| {
        line.windows(pair.len())
            .any(|window| window.iter().zip(pair).all(|(a, b)| a == b))
    };
    for (pair, lack) in [
        (&["--cap-drop", "ALL"][..], "does not drop its capabilities"),
        (
            &["--security-opt", "no-new-privileges"][..],
            "can gain privileges",
        ),
        (
            &["--tmpfs", container::TMPFS][..],
            "does not keep its data in the capped temporary directory",
        ),
    ] {
        if !has(pair) {
            return Err(format!("the database's container {lack}"));
        }
    }
    let values_of = |flag: &str| -> Vec<&str> {
        line.windows(2)
            .filter(|pair| pair[0] == flag)
            .map(|pair| pair[1].as_str())
            .collect()
    };
    let users = values_of("--user");
    if users.is_empty() || users.iter().any(|user| user.split(':').next() == Some("0")) {
        return Err("the database's container does not run as the run's user".to_owned());
    }
    let networks = values_of("--network");
    if networks.len() != 1 || !networks[0].starts_with(PREFIX) {
        return Err(format!(
            "the database's container is not on exactly one network of the run's own: {networks:?}"
        ));
    }
    if let Some(widening) = line.iter().find(|word| {
        WIDENING
            .iter()
            .any(|flag| word == flag || word.starts_with(&format!("{flag}=")))
    }) {
        return Err(format!("the database's container is given {widening}"));
    }
    let options = values_of("--security-opt");
    if options.iter().any(|option| *option != "no-new-privileges") {
        return Err(
            "the database's container has a security option that is not no-new-privileges"
                .to_owned(),
        );
    }
    if line
        .iter()
        .any(|word| word.starts_with(&format!("{PASSWORD_VARIABLE}=")))
    {
        return Err("the database's password is in the command line".to_owned());
    }
    if line
        .iter()
        .any(|word| word.contains("PROXY") || word.contains("proxy"))
    {
        return Err(
            "the database's container is told of a proxy, which it has no network to reach"
                .to_owned(),
        );
    }
    Ok(())
}

/// Start the run's database: make its network, start the server from the run's image on it, wait
/// for it to answer, and check that a container on the run's network connects with the address
/// the run will be given. The run's commands are put on the network from here on.
///
/// `run` names the run (what [`crate::run_database::run_name`] makes of its id) and `owner` the
/// runs directory it is kept in, for the sweep.
///
/// # Errors
///
/// Why the run has none: the image holds no PostgreSQL, or what was started could not be reached,
/// in which case nothing of it is left.
pub fn start(run: &str, owner: &str) -> Result<String, Without> {
    start_within(run, owner, READY_WITHIN)
}

/// As [`start`], waiting `within` for the server to answer.
///
/// # Errors
///
/// As [`start`].
pub fn start_within(run: &str, owner: &str, within: Duration) -> Result<String, Without> {
    let image = container::image()
        .ok_or_else(|| Without::Failed("nothing is contained, so there is no image".to_owned()))?;
    let has = container::probe(&["sh", "-c", HAS_POSTGRES])
        .map_err(|error| Without::Failed(format!("docker could not be started: {error}")))?
        .ok_or_else(|| Without::Failed("nothing is contained".to_owned()))?;
    if has.code != Some(0) {
        return Err(Without::NoPostgres);
    }
    let password = random::bytes::<24>()
        .map(|bytes| random::hex(&bytes))
        .map_err(|error| Without::Failed(format!("could not get random bytes: {error}")))?;
    let name = name_of(run);
    // What an earlier start of this run left, which is in the way of the names.
    remove(&name);

    if let Err(why) = said(&network_line(run, owner)[1..]) {
        return Err(Without::Failed(format!(
            "the run's database network could not be made: {why}"
        )));
    }
    let mut line = sidecar_line(run, owner, &image);
    line.remove(0);
    let started = docker(&line).env(PASSWORD_VARIABLE, &password).output();
    match started {
        Ok(output) if output.status.success() => {}
        Ok(output) => {
            remove(&name);
            return Err(Without::Failed(format!(
                "the run's database could not be started: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            )));
        }
        Err(error) => {
            remove(&name);
            return Err(Without::Failed(format!(
                "docker could not be started: {error}"
            )));
        }
    }
    let url = format!("postgres://{ROLE}:{password}@{name}:{PORT}/{DATABASE}");
    container::use_database_network(Some(name.clone()));
    if let Err(why) = wait_until_reachable(&url, &name, within) {
        stop_named(&name);
        return Err(Without::Failed(why));
    }
    *CURRENT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Running {
        name,
        url: url.clone(),
    });
    Ok(url)
}

/// Wait for a container on the run's network to connect to `url`, as the run's commands will.
fn wait_until_reachable(url: &str, name: &str, within: Duration) -> Result<(), String> {
    let began = Instant::now();
    loop {
        match reachable(url) {
            Ok(()) => return Ok(()),
            Err(why) => {
                let status = said(&words(&["inspect", "--format", "{{.State.Status}}", name]))
                    .unwrap_or_default();
                if matches!(status.as_str(), "exited" | "dead") {
                    return Err(format!(
                        "the run's database ended, and so could not be reached from the run's network: {why}; {}",
                        logs(name)
                    ));
                }
                if began.elapsed() > within {
                    return Err(format!(
                        "the run's database could not be reached from the run's network within {} seconds: {why}; {}",
                        within.as_secs().max(1),
                        logs(name)
                    ));
                }
            }
        }
        std::thread::sleep(READY_POLL);
    }
}

/// The last of what the database's container said, for a person to read.
fn logs(name: &str) -> String {
    said(&words(&["logs", "--tail", "20", name])).unwrap_or_default()
}

/// Whether a container on the run's network connects to `url` and runs a query there.
///
/// # Errors
///
/// Why it does not.
pub fn reachable(url: &str) -> Result<(), String> {
    let asked = container::probe_with(
        &["sh", "-c", CONNECT],
        &[(URL_VARIABLE, url), ("PGCONNECT_TIMEOUT", "5")],
    )
    .map_err(|error| format!("docker could not be started: {error}"))?
    .ok_or_else(|| "nothing is contained".to_owned())?;
    if asked.code == Some(0) && asked.stdout.trim() == "1" {
        Ok(())
    } else {
        Err(format!(
            "the database could not be reached from the run's network: {}",
            asked.stderr.trim()
        ))
    }
}

/// The address of the run's database, where it has one.
#[must_use]
pub fn url() -> Option<String> {
    CURRENT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref()
        .map(|running| running.url.clone())
}

/// Say why the run has no database, for the agent to be told, or that the reason is gone.
pub fn set_absence(why: Option<String>) {
    *ABSENCE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = why;
}

/// Why the run has no database, where it was said.
#[must_use]
pub fn absence() -> Option<String> {
    ABSENCE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

/// Remove the run's database and its network, and put the run's commands back on the limited
/// network alone. Nothing where the run has none.
pub fn stop() {
    container::use_database_network(None);
    let running = CURRENT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();
    if let Some(running) = running {
        stop_named(&running.name);
    }
}

fn stop_named(name: &str) {
    container::use_database_network(None);
    remove(name);
}

/// Remove the container and the network called `name`, whichever of them exists.
fn remove(name: &str) {
    let _ = said(&words(&["rm", "--force", name]));
    let _ = said(&words(&["network", "rm", name]));
}

/// Remove one run's database, wherever it was started: used by the worker when its executor has
/// ended, however it ended, which an executor that was killed could not do for itself.
pub fn drop_run(run: &str) {
    remove(&name_of(run));
}

/// Remove the databases of runs under `owner` that are not in `going`, which a killed executor or
/// worker left behind, and say which. Only what carries the label of this runs directory is
/// touched, and never the container or network of a run that is going. A machine with no `docker`
/// has nothing to sweep.
#[must_use]
pub fn drop_strays(owner: &str, going: &[String]) -> Vec<String> {
    let filter = format!("label={OWNER_LABEL}={owner}");
    let mut found = Vec::new();
    for arguments in [
        words(&["ps", "--all", "--filter", &filter, "--format", "{{.Names}}"]),
        words(&[
            "network",
            "ls",
            "--filter",
            &filter,
            "--format",
            "{{.Name}}",
        ]),
    ] {
        for name in said(&arguments).unwrap_or_default().lines() {
            let name = name.trim().to_owned();
            let is_over = name.starts_with(PREFIX) && !going.iter().any(|run| name_of(run) == name);
            if is_over && !found.contains(&name) {
                found.push(name);
            }
        }
    }
    for name in &found {
        remove(name);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_holds_only_what_docker_allows() {
        assert_eq!(name_of("heph_wl_1"), "heph-db-heph_wl_1");
        assert_eq!(name_of("a b/c:d"), "heph-db-a_b_c_d");
    }

    #[test]
    fn the_script_that_serves_the_database_gives_the_run_user_an_entry_and_only_the_runs_role_the_network()
     {
        assert!(SERVE.contains("libnss_wrapper.so"));
        assert!(SERVE.contains("host all run 0.0.0.0/0 scram-sha-256"));
        assert!(
            !SERVE.contains("host all run 0.0.0.0/0 trust"),
            "the network is not trusted"
        );
        // The password is read from the environment inside the container, not written here.
        assert!(SERVE.contains("\\getenv pw HEPH_DB_PASSWORD"));
    }
}
