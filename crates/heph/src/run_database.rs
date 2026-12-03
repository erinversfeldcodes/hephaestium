//! A Postgres cluster of the runtime's own, which holds nothing but the databases runs are
//! given. Each run has a role of its own that is not a superuser, so a mistake in what a run
//! does cannot reach any database that is a person's, or another run's.
//!
//! This is not a sandbox. A run is a process of the person's, and can connect to any server
//! that trusts them.

use std::fs::{File, OpenOptions};
use std::io::Write as _;
use std::net::TcpListener;
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::time::{Duration, Instant};

use rustix::fs::{FlockOperation, flock};

use crate::{layout, random};

/// The variable the executor is given a run's database in. It is the only way one reaches a
/// run: the executor makes, drops and names none.
pub const URL_VARIABLE: &str = "HEPH_RUN_DATABASE_URL";

/// The variable that named a server of a person's for runs to be given databases on. It is no
/// longer read, since that server's role could reach whatever else was on it.
pub const FORMER_SERVER_VARIABLE: &str = "HEPH_TEST_DATABASE_SERVER";

/// The variable that names the directory holding the Postgres server binaries.
pub const BIN_VARIABLE: &str = "HEPH_POSTGRES_BIN";

/// The role that makes and drops the runs' roles. It is the cluster's superuser and no run
/// is ever given it.
const ADMIN: &str = "heph_admin";

/// What the name of every run's role and database starts with.
const PREFIX: &str = "heph_";

/// How many seconds `psql` waits to connect. The server is on this machine and answers at
/// once when it is up, so one that has not answered by then is not going to.
const CONNECT_SECONDS: &str = "10";

/// How long one statement may take. They make and drop roles and small databases, and the
/// eleven tests that run some hundreds of them take under five seconds together, so a minute is
/// a server that is stuck and not one that is slow.
const STATEMENT: Duration = Duration::from_mins(1);

/// How long `initdb` or `pg_ctl` may take. `pg_ctl` gives up by itself after [`WAIT_SECONDS`],
/// and `initdb` takes a few seconds, so twice that long is a program that is stuck.
const PROGRAM: Duration = Duration::from_mins(2);

/// How long the cluster's lock is waited for. Its holder at worst starts the server, which
/// `pg_ctl` gives up on after a minute, and runs a few statements, which take seconds; held
/// twice that long, it is stuck.
const LOCK_WAIT: Duration = Duration::from_mins(2);

/// How often a wait for the lock, or for a command, looks again.
const LOCK_POLL: Duration = Duration::from_millis(50);

/// The longest a Postgres name may be.
const NAME_LIMIT: usize = 63;

/// How long `pg_ctl` waits for the server to start or stop. A cluster of throwaway databases
/// starts in a second or two, so a minute is a server that is not coming.
const WAIT_SECONDS: &str = "60";

/// The directory of the Postgres server binaries: the one [`BIN_VARIABLE`] names and no
/// other when it is set, else the first on `PATH` or in a usual place that holds a server,
/// not only a client. `lookup` reads the environment.
#[must_use]
pub fn find_bin(lookup: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let holds_a_server = |directory: &Path| {
        ["pg_ctl", "initdb", "postgres", "psql"]
            .iter()
            .all(|name| directory.join(name).is_file())
    };
    if let Some(named) = lookup(BIN_VARIABLE).filter(|named| !named.is_empty()) {
        let named = PathBuf::from(named);
        return holds_a_server(&named).then_some(named);
    }
    let on_path = lookup("PATH")
        .map(|path| std::env::split_paths(&path).collect::<Vec<_>>())
        .unwrap_or_default();
    on_path
        .into_iter()
        .chain(usual_places())
        .find(|directory| holds_a_server(directory))
}

/// Where a package manager puts a server that is not on `PATH`, newest version first.
fn usual_places() -> Vec<PathBuf> {
    let mut found: Vec<(u32, PathBuf)> = Vec::new();
    let versions = |parent: &str, prefix: &str| -> Vec<(u32, PathBuf)> {
        std::fs::read_dir(parent)
            .into_iter()
            .flatten()
            .flatten()
            // An entry whose name is not text or is not a version is not an installation.
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                let version = name.strip_prefix(prefix)?.parse().ok()?;
                Some((version, entry.path().join("bin")))
            })
            .collect()
    };
    found.extend(versions("/opt/homebrew/opt", "postgresql@"));
    found.extend(versions("/usr/local/opt", "postgresql@"));
    found.extend(versions("/usr/lib/postgresql", ""));
    found.sort_by_key(|(version, _)| std::cmp::Reverse(*version));
    found.into_iter().map(|(_, directory)| directory).collect()
}

/// Where the cluster is kept: beside the directory the runs are kept in, not inside it, so
/// that clearing old runs never reaches it, and named after that directory, so that two runs
/// directories side by side never share one. A sweep knows only the runs of its own
/// directory, and would take another's for ones that are over.
#[must_use]
pub fn state_beside(runs: &Path) -> PathBuf {
    let mut name = runs.file_name().unwrap_or_default().to_os_string();
    name.push("-postgres");
    runs.parent().unwrap_or(runs).join(name)
}

/// Why a run has no database.
#[derive(Debug)]
pub enum Without {
    /// This machine has no Postgres server, or it could not be used: the run goes on
    /// without one, and is told.
    Unavailable(String),
    /// The role made for it could drop what it did not make: the run is not started.
    Unsafe(String),
}

/// A database a run holds, dropped with its role when this is dropped. The cluster runs only
/// while some run holds one, so no server is left behind by a program that has ended.
#[derive(Debug)]
pub struct Given {
    server: Server,
    database: Database,
}

impl Given {
    /// A database for the run on the cluster beside `runs`.
    ///
    /// # Errors
    ///
    /// Returns why the run has none.
    pub fn to(
        run: &str,
        runs: &Path,
        lookup: impl Fn(&str) -> Option<String>,
    ) -> Result<Self, Without> {
        let bin = find_bin(lookup).ok_or_else(|| {
            Without::Unavailable(format!(
                "no Postgres server is installed here (name its directory in {BIN_VARIABLE})"
            ))
        })?;
        let state = state_beside(runs);
        make_state(&state).map_err(Without::Unavailable)?;
        // Held from the start of the server to the making of the role, so that a run ending
        // at this moment does not find no role and stop what is about to be used.
        let _held = lock(&state.join("lock")).map_err(Without::Unavailable)?;
        let server = Server::start_held(&bin, &state).map_err(Without::Unavailable)?;
        match server.database(run) {
            Ok(database) => Ok(Self { server, database }),
            Err(why) => {
                // No `Given` will be dropped for what was made on the way, so it goes now.
                if let Err(left) = server.release(&run_name(run)) {
                    eprintln!(
                        "heph: the database or server of a run that got neither was left behind: {left}"
                    );
                }
                match why {
                    NotGiven::Unsafe(why) => Err(Without::Unsafe(why)),
                    NotGiven::Failed(why) => Err(Without::Unavailable(why)),
                }
            }
        }
    }

    #[must_use]
    pub fn url(&self) -> &str {
        &self.database.url
    }
}

impl Drop for Given {
    fn drop(&mut self) {
        // A run that ended is not failed for a database that could not be dropped: it says
        // so, and the next worker to start drops it.
        let ended = lock(&self.server.state.join("lock"))
            .and_then(|_held| self.server.release(&self.database.name));
        if let Err(why) = ended {
            eprintln!(
                "heph: the database {} or its server was left behind: {why}",
                self.database.name
            );
        }
    }
}

/// What a sweep for the databases of runs that are over did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Strays {
    /// The runs whose role and databases were dropped.
    pub dropped: Vec<String>,
    /// The databases no run owns, which are not the runtime's to drop.
    pub left_alone: Vec<String>,
}

/// Drop what runs that are over left on the cluster beside `runs`, as a run does that was
/// killed before it could. A run is over when nothing holds its directory, and only a role
/// the cluster gives runs, with what it owns, is ever dropped. A machine with no cluster
/// has nothing to sweep.
///
/// # Errors
///
/// Returns why the cluster could not be asked.
pub fn drop_strays(runs: &Path, lookup: impl Fn(&str) -> Option<String>) -> Result<Strays, String> {
    let state = state_beside(runs);
    if !state.join("data").join("PG_VERSION").is_file() {
        return Ok(Strays::default());
    }
    let Some(bin) = find_bin(lookup) else {
        return Ok(Strays::default());
    };
    // A run holds its directory before it asks for a database, so with the cluster's lock
    // held none can be given one that is not seen to be going.
    let _held = lock(&state.join("lock"))?;
    let server = Server::start_held(&bin, &state)?;
    let going = held_runs(runs);
    let mut swept = Strays::default();
    for name in server.runs()? {
        if !going.contains(&name) {
            server.drop_run(&name)?;
            swept.dropped.push(name);
        }
    }
    swept.left_alone = server
        .admin(&format!(
            "select d.datname from pg_database d join pg_roles r on r.oid = d.datdba \
             where r.rolname = '{ADMIN}' and not d.datistemplate and d.datname <> 'postgres' order by 1",
        ))?
        .lines()
        .map(str::to_owned)
        .collect();
    if server.runs()?.is_empty() {
        server.stop()?;
    }
    Ok(swept)
}

/// The names the databases of the runs now going have. A run's directory is
/// `<runs>/<repository>/<ticket>-<id>`.
fn held_runs(runs: &Path) -> Vec<String> {
    let inside = |directory: &Path| -> Vec<PathBuf> {
        std::fs::read_dir(directory)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .collect()
    };
    inside(runs)
        .iter()
        .flat_map(|repository| inside(repository))
        .filter(|run| crate::run_lock::is_held(run))
        .filter_map(|run| {
            let name = run.file_name()?.to_str()?;
            layout::parts(name).map(|(_, id)| run_name(id))
        })
        .collect()
}

/// Why the cluster did not give a run a database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotGiven {
    /// The role made for it could drop what it did not make.
    Unsafe(String),
    /// It could not be made, or the cluster could not be asked about it.
    Failed(String),
}

impl std::fmt::Display for NotGiven {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsafe(why) | Self::Failed(why) => f.write_str(why),
        }
    }
}

impl From<String> for NotGiven {
    fn from(why: String) -> Self {
        Self::Failed(why)
    }
}

/// A run's database, and how it is connected to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Database {
    /// The name of the database, and of the role that owns it.
    pub name: String,
    pub url: String,
}

/// The cluster, running.
#[derive(Debug, Clone)]
pub struct Server {
    bin: PathBuf,
    state: PathBuf,
    port: u16,
    password: String,
}

impl Server {
    /// The cluster kept under `state`, made if it is not there and started if it is not
    /// running.
    ///
    /// # Errors
    ///
    /// Returns why it could not be made or started.
    pub fn start(bin: &Path, state: &Path) -> Result<Self, String> {
        make_state(state)?;
        // One program at a time makes or starts the cluster.
        let _held = lock(&state.join("lock"))?;
        Self::start_held(bin, state)
    }

    /// As [`Server::start`], for a caller that holds the cluster's lock.
    fn start_held(bin: &Path, state: &Path) -> Result<Self, String> {
        let data = state.join("data");
        let password_file = state.join("admin.password");
        if !data.join("PG_VERSION").is_file() {
            initialise(bin, &data, &password_file)?;
        }
        let password = std::fs::read_to_string(&password_file)
            .map_err(|e| format!("could not read {}: {e}", password_file.display()))?;
        let password = password.trim().to_owned();
        let port_file = state.join("port");
        // Held under the cluster's lock like the rest, so it is bounded like the rest.
        let running = bounded(
            Command::new(bin.join("pg_ctl"))
                .arg("status")
                .arg("-D")
                .arg(&data),
            "",
            PROGRAM,
        )
        .is_ok_and(|output| output.status.success());
        // A port file that cannot be read or holds no number is the one error said below.
        let port = if running {
            std::fs::read_to_string(&port_file)
                .ok()
                .and_then(|text| text.trim().parse().ok())
                .ok_or_else(|| {
                    format!("the cluster runs and {} names no port", port_file.display())
                })?
        } else {
            let port = free_port()?;
            std::fs::write(&port_file, format!("{port}\n"))
                .map_err(|e| format!("could not write {}: {e}", port_file.display()))?;
            // Nothing here is worth surviving a power cut, so writes are not waited on.
            let settings = format!(
                "-p {port} -c listen_addresses=127.0.0.1 -c unix_socket_directories='' -c fsync=off"
            );
            let log = state.join("server.log");
            done(
                Command::new(bin.join("pg_ctl"))
                    .args(["start", "-w", "-t", WAIT_SECONDS, "-D"])
                    .arg(&data)
                    .arg("-l")
                    .arg(&log)
                    .args(["-o", &settings]),
                &format!(
                    "the Postgres of the runs did not start (see {})",
                    log.display()
                ),
            )?;
            port
        };
        Ok(Self {
            bin: bin.to_owned(),
            state: state.to_owned(),
            port,
            password,
        })
    }

    /// The directory of the binaries the cluster runs on.
    #[must_use]
    pub fn bin(&self) -> &Path {
        &self.bin
    }

    /// Drop what the run has here, and stop the cluster when no run is left. The caller holds
    /// the cluster's lock.
    fn release(&self, name: &str) -> Result<(), String> {
        self.drop_run(name)?;
        if self.runs()?.is_empty() {
            self.stop()?;
        }
        Ok(())
    }

    /// Stop the cluster.
    ///
    /// # Errors
    ///
    /// Returns why `pg_ctl` could not stop it.
    pub fn stop(&self) -> Result<(), String> {
        done(
            Command::new(self.bin.join("pg_ctl"))
                .args(["stop", "-w", "-m", "fast", "-t", WAIT_SECONDS, "-D"])
                .arg(self.state.join("data")),
            "the Postgres of the runs did not stop",
        )
    }

    /// An empty database for the run, owned by a role of its own that is not a superuser. A
    /// database the run was given before is dropped first.
    ///
    /// # Errors
    ///
    /// Returns why it could not be made, or that the role made could drop what it did not
    /// make, in which case it is not given.
    pub fn database(&self, run: &str) -> Result<Database, NotGiven> {
        let name = run_name(run);
        self.drop_run(&name)?;
        let password = secret()?;
        // The names are made of letters, digits and underscores, and the password of hex.
        self.admin(&format!(
            "create role \"{name}\" login password '{password}' nosuperuser nocreaterole noreplication createdb"
        ))?;
        self.admin(&format!("create database \"{name}\" owner \"{name}\""))?;
        self.admin(&format!(
            "revoke connect, temporary on database \"{name}\" from public"
        ))?;
        self.refuse_if_able_to_drop_others(&name)?;
        Ok(Database {
            url: format!(
                "postgres://{name}:{password}@127.0.0.1:{}/{name}",
                self.port
            ),
            name,
        })
    }

    /// Refuse a role that can drop a database it did not make: it is a superuser, or a member
    /// of a role that owns another. Every role is asked about before a run is given it.
    ///
    /// # Errors
    ///
    /// Returns that the role could, or why the cluster could not say.
    pub fn refuse_if_able_to_drop_others(&self, name: &str) -> Result<(), NotGiven> {
        let able = self.admin(&format!(
            "select r.rolsuper or exists (select 1 from pg_database d join pg_roles o on o.oid = d.datdba \
             where o.rolname <> r.rolname and pg_has_role(r.oid, o.oid, 'member')) \
             from pg_roles r where r.rolname = '{name}'"
        ))?;
        if able == "f" {
            return Ok(());
        }
        Err(NotGiven::Unsafe(format!(
            "the role {name} could drop a database the run did not make, so the run is not given it"
        )))
    }

    /// The runs that have a role here.
    ///
    /// # Errors
    ///
    /// Returns why the cluster could not say.
    pub fn runs(&self) -> Result<Vec<String>, String> {
        let listed = self.admin(&format!(
            "select rolname from pg_roles where starts_with(rolname, '{PREFIX}') \
             and rolname <> '{ADMIN}' order by 1",
        ))?;
        Ok(listed.lines().map(str::to_owned).collect())
    }

    /// Drop every database the run's role owns, with whoever is connected, and the role.
    /// One that is not there is already dropped.
    ///
    /// # Errors
    ///
    /// Returns that the name is not a run's, or why it could not be dropped.
    pub fn drop_run(&self, name: &str) -> Result<(), String> {
        if !is_run_name(name) {
            return Err(format!("'{name}' is not a run's name, and is left alone"));
        }
        let owned = self.admin(&format!(
            "select datname from pg_database d join pg_roles r on r.oid = d.datdba where r.rolname = '{name}'"
        ))?;
        for database in owned.lines() {
            // A run chose this name itself, so it is quoted as an identifier.
            let quoted = database.replace('"', "\"\"");
            self.admin(&format!(
                "drop database if exists \"{quoted}\" with (force)"
            ))?;
        }
        self.admin(&format!("drop role if exists \"{name}\""))?;
        Ok(())
    }

    /// Run one statement as the cluster's superuser and give what it printed.
    fn admin(&self, sql: &str) -> Result<String, String> {
        let mut psql = Command::new(self.bin.join("psql"));
        psql.args(["--no-psqlrc", "--quiet", "--set=ON_ERROR_STOP=1", "-At"])
            .args(["-h", "127.0.0.1", "-p", &self.port.to_string(), "-U", ADMIN])
            .args(["-d", "postgres", "-f", "-"])
            // The password goes by the environment and the statement by standard input, so
            // neither is in the list of processes.
            .env("PGPASSWORD", &self.password)
            .env("PGCONNECT_TIMEOUT", CONNECT_SECONDS);
        let output = bounded(&mut psql, sql, STATEMENT)
            .map_err(|e| format!("psql could not be run: {e}"))?;
        if output.status.success() {
            Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
        } else {
            Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
        }
    }
}

/// Run a command with `input` on its standard input and give what it wrote, or end it when it
/// has not ended by itself within `limit`.
fn bounded(command: &mut Command, input: &str, limit: Duration) -> Result<Output, String> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    // Threads of their own write and read, so that a command which does neither cannot hold this
    // one past the limit; this one keeps the child, so it is the one that stops it.
    let input = input.to_owned();
    let writer = child
        .stdin
        .take()
        .map(|mut stdin| std::thread::spawn(move || stdin.write_all(input.as_bytes())));
    let out = child.stdout.take().map(drain);
    let err = child.stderr.take().map(drain);
    let status = waited(&mut child, limit)?;
    // A command that ended without reading what it was given is not an error of this one.
    if let Some(Ok(Err(error))) = writer.map(std::thread::JoinHandle::join)
        && error.kind() != std::io::ErrorKind::BrokenPipe
    {
        return Err(error.to_string());
    }
    let collect = |pipe: Option<std::thread::JoinHandle<Vec<u8>>>| {
        pipe.and_then(|reader| reader.join().ok())
            .unwrap_or_default()
    };
    Ok(Output {
        status,
        stdout: collect(out),
        stderr: collect(err),
    })
}

/// Everything a pipe holds until it ends.
fn drain(mut pipe: impl std::io::Read + Send + 'static) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = pipe.read_to_end(&mut bytes);
        bytes
    })
}

/// The name a run's role and database have: made from the run's id, so that no two share one.
#[must_use]
pub fn run_name(run: &str) -> String {
    let safe: String = run
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    format!("{PREFIX}{safe}").chars().take(NAME_LIMIT).collect()
}

fn is_run_name(name: &str) -> bool {
    name != ADMIN
        && name.len() <= NAME_LIMIT
        && name.strip_prefix(PREFIX).is_some_and(|rest| {
            !rest.is_empty()
                && rest
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        })
}

fn make_state(state: &Path) -> Result<(), String> {
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(state)
        .map_err(|e| format!("could not make {}: {e}", state.display()))
}

fn initialise(bin: &Path, data: &Path, password_file: &Path) -> Result<(), String> {
    // Made beside where it belongs and moved there when whole, so that a directory in its
    // place is a cluster and never part of one: `initdb` writes `PG_VERSION` early, and one
    // that was stopped would otherwise be taken for made. What an earlier attempt left is
    // cleared from both.
    let making = data.with_extension("making");
    for left in [data, &making] {
        match std::fs::remove_dir_all(left) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(format!("could not clear {}: {e}", left.display()));
            }
            _ => {}
        }
    }
    let mut file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .mode(0o600)
        .open(password_file)
        .map_err(|e| format!("could not make {}: {e}", password_file.display()))?;
    writeln!(file, "{}", secret()?)
        .map_err(|e| format!("could not write {}: {e}", password_file.display()))?;
    done(
        Command::new(bin.join("initdb"))
            .args(["-U", ADMIN, "--auth=scram-sha-256", "--encoding=UTF8"])
            .arg(format!("--pwfile={}", password_file.display()))
            .arg("-D")
            .arg(&making),
        "the Postgres of the runs could not be made",
    )?;
    std::fs::rename(&making, data)
        .map_err(|e| format!("could not move the new cluster to {}: {e}", data.display()))
}

/// Wait for a command for no longer than `limit`, and stop it when that has passed.
fn waited(child: &mut Child, limit: Duration) -> Result<ExitStatus, String> {
    let began = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) if began.elapsed() < limit => std::thread::sleep(LOCK_POLL),
            Ok(None) => {
                // One that ended in this instant is not there to be stopped, and is still
                // waited for below so that nothing of it is left.
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!(
                    "it did not end within {} seconds and was stopped",
                    limit.as_secs()
                ));
            }
            Err(e) => return Err(e.to_string()),
        }
    }
}

/// Run a command and say why it failed when it does.
fn done(command: &mut Command, failed: &str) -> Result<(), String> {
    done_within(command, failed, PROGRAM)
}

/// As [`done`], ending the command when it has not ended within `limit`.
fn done_within(command: &mut Command, failed: &str, limit: Duration) -> Result<(), String> {
    // The server `pg_ctl` starts outlives it and would hold a pipe open, so what is said is
    // taken through a file.
    let said = std::env::temp_dir().join(format!("heph-pg-{}-{}", std::process::id(), secret()?));
    let out = File::create(&said).map_err(|e| format!("{failed}: {e}"))?;
    let status = out
        .try_clone()
        .and_then(|errors| {
            command
                .stdin(Stdio::null())
                .stdout(Stdio::from(out))
                .stderr(Stdio::from(errors))
                .spawn()
        })
        .map_err(|e| format!("{failed}: {e}"))
        .and_then(|mut child| waited(&mut child, limit).map_err(|e| format!("{failed}: {e}")));
    let text = std::fs::read_to_string(&said).unwrap_or_default();
    // A file left in the temporary directory is cleared by the system.
    let _ = std::fs::remove_file(&said);
    if status?.success() {
        Ok(())
    } else {
        Err(format!("{failed}: {}", text.trim()))
    }
}

fn lock(path: &Path) -> Result<File, String> {
    lock_within(path, LOCK_WAIT)
}

/// The lock on `path`, waited for no longer than `wait`.
fn lock_within(path: &Path, wait: Duration) -> Result<File, String> {
    let file = crate::lockfile::open(path)?;
    let began = Instant::now();
    loop {
        match flock(&file, FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => return Ok(file),
            Err(rustix::io::Errno::WOULDBLOCK) if began.elapsed() < wait => {
                std::thread::sleep(LOCK_POLL);
            }
            Err(rustix::io::Errno::WOULDBLOCK) => {
                return Err(format!(
                    "{} is still held after {} seconds",
                    path.display(),
                    wait.as_secs()
                ));
            }
            Err(e) => return Err(format!("could not lock {}: {e}", path.display())),
        }
    }
}

/// A port nothing listens on at this moment.
fn free_port() -> Result<u16, String> {
    TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .map(|address| address.port())
        .map_err(|e| format!("could not find a free port: {e}"))
}

/// A password no one could guess: 24 random bytes, as hex.
fn secret() -> Result<String, String> {
    random::bytes::<24>()
        .map(|bytes| random::hex(&bytes))
        .map_err(|e| format!("could not get random bytes: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_runs_have_two_names_each_of_a_length_postgres_allows() {
        assert_eq!(run_name("Abc-123"), "heph_abc_123");
        assert_ne!(run_name("abc-123"), run_name("abc-124"));
        assert_eq!(run_name(&"x".repeat(100)).len(), NAME_LIMIT);
        assert!(is_run_name(&run_name(&"x".repeat(100))));
    }

    #[test]
    fn the_clusters_own_role_and_other_peoples_databases_are_not_runs_names() {
        for name in [
            "heph_admin",
            "hephaestium_dev",
            "postgres",
            "heph_",
            "heph_A",
            "heph_a b",
        ] {
            assert!(!is_run_name(name), "{name}");
        }
    }

    #[test]
    fn a_command_that_stalls_is_ended_at_its_bound_and_says_so() {
        let began = Instant::now();
        let ended = bounded(
            Command::new("sh").args(["-c", "sleep 60"]),
            "",
            Duration::from_millis(500),
        )
        .expect_err("it never ends by itself");

        assert!(ended.contains("did not end within"), "{ended}");
        assert!(began.elapsed() < Duration::from_secs(30), "{ended}");
    }

    #[test]
    fn what_a_command_is_given_comes_back_with_what_it_wrote_and_how_it_ended() {
        let said = bounded(
            Command::new("sh").args(["-c", "cat; echo problem >&2; exit 3"]),
            "hello",
            Duration::from_secs(30),
        )
        .expect("it ended");

        assert_eq!(String::from_utf8_lossy(&said.stdout), "hello");
        assert_eq!(String::from_utf8_lossy(&said.stderr).trim(), "problem");
        assert_eq!(said.status.code(), Some(3));
    }

    #[test]
    fn a_command_that_never_reads_what_it_is_given_is_not_an_error_of_ours() {
        let big = "x".repeat(1 << 20);

        let said =
            bounded(&mut Command::new("true"), &big, Duration::from_secs(30)).expect("it ended");

        assert!(said.status.success());
    }

    #[test]
    fn a_program_that_stalls_is_ended_at_its_bound_and_says_so() {
        let ended = done_within(
            Command::new("sh").args(["-c", "sleep 60"]),
            "the Postgres of the runs could not be made",
            Duration::from_millis(500),
        )
        .expect_err("it never ends by itself");

        assert!(ended.contains("could not be made"), "{ended}");
        assert!(ended.contains("did not end within"), "{ended}");
    }

    #[test]
    fn a_command_that_ends_gives_what_it_was_given_and_what_it_said() {
        let said = bounded(
            &mut Command::new("cat"),
            "select 1",
            Duration::from_secs(30),
        )
        .expect("it ends");

        assert_eq!(said.stdout, b"select 1");
        assert!(said.status.success());
    }

    #[test]
    fn a_lock_another_holds_is_waited_for_only_so_long() {
        let path = std::env::temp_dir().join(format!("heph-db-lock-{}", std::process::id()));
        let held = lock(&path).expect("the first");

        let refused = lock_within(&path, Duration::from_millis(300)).expect_err("it is held");

        assert!(refused.contains("still held"), "{refused}");
        drop(held);
        assert!(lock_within(&path, Duration::from_millis(300)).is_ok());
        // A file left in the temporary directory is the system's to clear.
        let _ = std::fs::remove_file(&path);
    }
}
