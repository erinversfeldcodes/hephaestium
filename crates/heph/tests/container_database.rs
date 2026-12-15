//! A contained run's database: PostgreSQL started for the run in a container of the run's own
//! image, on a network only that run's containers share, and removed with the run.
//!
//! The container is a stand-in `docker` (`tests/common/stand_in_docker.sh`) that keeps the
//! containers and networks it is asked for as files, and says a database is reachable only from a
//! container that is on the network the database is on. No real image or daemon is used here.

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use heph::container::{self, Spec};
use heph::container_database::{self as database, Without};

const WITH_POSTGRES: &str = "acme/app-worker:1";
const WITHOUT_POSTGRES: &str = "heph-worker:1";
const OWNER: &str = "/runs";
const RUN: &str = "heph_wl_one";

/// What these tests share: the process's search path and the one container spec.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

struct Rig {
    state: PathBuf,
    _guard: MutexGuard<'static, ()>,
}

impl Rig {
    fn new(name: &str, image: &str) -> Self {
        let guard = ONE_AT_A_TIME
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let root = std::env::temp_dir().join(format!("heph-cdb-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let bin = root.join("bin");
        std::fs::create_dir_all(&bin).expect("a directory");
        let state = root.join("state");
        let script = include_str!("common/stand_in_docker.sh")
            .replace("@STATE@", &state.display().to_string())
            .replace("@IMAGES@", &format!("{WITH_POSTGRES}|{WITHOUT_POSTGRES}"))
            .replace("@HOOK_VERSION@", "0.0.0");
        let docker = bin.join("docker");
        std::fs::write(&docker, script).expect("a script");
        std::fs::set_permissions(&docker, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        std::fs::create_dir_all(state.join("postgres-images")).expect("a directory");
        // SAFETY: the tests of this file run one at a time, under the lock held by `_guard`, and
        // no other thread reads the environment while one is changing it.
        unsafe {
            std::env::set_var(
                "PATH",
                format!("{}:/usr/bin:/bin:/usr/sbin:/sbin", bin.display()),
            );
        }
        container::set(Some(Spec {
            image: image.to_owned(),
            network: Some("heph-run".to_owned()),
            proxy: Some("http://allowlist:3128".to_owned()),
            mount: root.join("work"),
        }));
        Self {
            state,
            _guard: guard,
        }
    }

    fn holds_postgres(&self, image: &str) {
        std::fs::write(
            self.state
                .join("postgres-images")
                .join(image.replace(['/', ':'], "_")),
            "",
        )
        .expect("a file");
    }

    fn names(&self, kind: &str) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.state.join(kind))
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    fn calls(&self) -> Vec<Vec<String>> {
        std::fs::read_to_string(self.state.join("calls.log"))
            .unwrap_or_default()
            .lines()
            .map(|line| {
                line.split('\u{1f}')
                    .filter(|word| !word.is_empty())
                    .map(str::to_owned)
                    .collect()
            })
            .collect()
    }

    fn content(&self, kind: &str, name: &str) -> String {
        std::fs::read_to_string(self.state.join(kind).join(name)).unwrap_or_default()
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        container::set(None);
        let _ = std::fs::remove_dir_all(self.state.parent().unwrap_or(Path::new("/nonexistent-x")));
    }
}

const SIDECAR: &str = "heph-db-heph_wl_one";

#[test]
fn an_image_with_postgres_is_given_a_database_that_is_started_and_reachable_from_the_runs_network()
{
    let rig = Rig::new("reach", WITH_POSTGRES);
    rig.holds_postgres(WITH_POSTGRES);

    let url = database::start(RUN, OWNER).expect("a database");

    assert!(url.starts_with("postgres://run:"), "{url}");
    assert!(url.contains(&format!("@{SIDECAR}:5432/")), "{url}");
    assert_eq!(database::url().as_deref(), Some(url.as_str()));
    // A network of the run's own, which reaches nothing outside it, and the one container on it.
    assert_eq!(rig.names("networks"), [SIDECAR]);
    assert_eq!(rig.names("containers"), [SIDECAR]);
    assert!(
        rig.content("networks", SIDECAR).starts_with("internal"),
        "{}",
        rig.content("networks", SIDECAR)
    );
    assert_eq!(
        rig.content("containers", SIDECAR).lines().next(),
        Some(format!(" {SIDECAR}").as_str())
    );
    // The run's commands are on that network as well as on the limited one, so they reach it.
    let line = container::wrap(&["psql".to_owned()], Path::new("/work"), &[]).join(" ");
    assert!(
        line.contains("--network heph-run --network heph-db-heph_wl_one"),
        "{line}"
    );
    assert_eq!(database::reachable(&url), Ok(()));
    database::stop();
}

#[test]
fn an_image_without_postgres_is_given_no_database_and_nothing_is_made_for_one() {
    let rig = Rig::new("none", WITHOUT_POSTGRES);

    let refused = database::start(RUN, OWNER).expect_err("no database");

    assert_eq!(refused, Without::NoPostgres);
    assert_eq!(database::url(), None);
    assert_eq!(rig.names("networks").len(), 0);
    assert_eq!(rig.names("containers").len(), 0);
    let line = container::wrap(&["psql".to_owned()], Path::new("/work"), &[]).join(" ");
    assert!(!line.contains("heph-db"), "{line}");
}

#[test]
fn stopping_the_run_removes_its_database_and_its_network_and_the_commands_leave_the_network() {
    let rig = Rig::new("stop", WITH_POSTGRES);
    rig.holds_postgres(WITH_POSTGRES);
    database::start(RUN, OWNER).expect("a database");

    database::stop();

    assert!(
        rig.names("networks").is_empty(),
        "{:?}",
        rig.names("networks")
    );
    assert_eq!(rig.names("containers").len(), 0);
    assert_eq!(database::url(), None);
    let line = container::wrap(&["true".to_owned()], Path::new("/work"), &[]).join(" ");
    assert!(!line.contains("heph-db"), "{line}");
}

#[test]
fn the_database_of_a_run_that_was_killed_is_dropped_by_the_sweep_and_one_still_going_is_kept() {
    let rig = Rig::new("strays", WITH_POSTGRES);
    rig.holds_postgres(WITH_POSTGRES);
    // What a killed executor leaves: its database and network, with nothing to remove them.
    database::start("heph_wl_dead", OWNER).expect("a database");
    database::start("heph_wl_live", OWNER).expect("a database");
    // Another worker's runs directory has databases of its own, which this sweep must not touch.
    database::start("heph_wl_other", "/another/runs").expect("a database");
    assert_eq!(rig.names("containers").len(), 3);

    let dropped = database::drop_strays(OWNER, &["heph_wl_live".to_owned()]);

    assert_eq!(dropped, ["heph-db-heph_wl_dead"]);
    assert_eq!(
        rig.names("containers"),
        ["heph-db-heph_wl_live", "heph-db-heph_wl_other"]
    );
    assert_eq!(
        rig.names("networks"),
        ["heph-db-heph_wl_live", "heph-db-heph_wl_other"]
    );
    database::drop_run("heph_wl_live");
    assert_eq!(rig.names("containers"), ["heph-db-heph_wl_other"]);
}

#[test]
fn a_database_whose_address_the_runs_network_does_not_reach_is_not_given_to_the_run() {
    // The planted violation: the database is up, and nothing on the run's network can connect.
    let rig = Rig::new("unreachable", WITH_POSTGRES);
    rig.holds_postgres(WITH_POSTGRES);
    std::fs::write(rig.state.join("unreachable"), "").expect("a file");

    // Still running and not answering, for as long as it is waited for.
    let refused = database::start_within(RUN, OWNER, std::time::Duration::from_secs(1))
        .expect_err("it is not reachable");
    assert!(
        matches!(&refused, Without::Failed(why) if why.contains("within 1 seconds")),
        "{refused}"
    );
    assert_eq!(rig.names("containers").len(), 0);
    // Ended, so it is not waited for at all.
    std::fs::write(rig.state.join("unreachable"), "exited").expect("a file");
    let refused = database::start(RUN, OWNER).expect_err("it is not reachable");

    assert!(
        matches!(&refused, Without::Failed(why) if why.contains("could not be reached")),
        "{refused}"
    );
    assert_eq!(database::url(), None);
    // What was started for it is removed, and no command is put on a network for it.
    assert_eq!(rig.names("containers").len(), 0);
    assert_eq!(rig.names("networks").len(), 0);
    let line = container::wrap(&["true".to_owned()], Path::new("/work"), &[]).join(" ");
    assert!(!line.contains("heph-db"), "{line}");
}

#[test]
fn an_address_on_no_network_the_run_is_on_fails_the_check() {
    let rig = Rig::new("elsewhere", WITH_POSTGRES);
    rig.holds_postgres(WITH_POSTGRES);
    let url = database::start(RUN, OWNER).expect("a database");

    // The host's own run database, which a container's loopback would never reach, and a name
    // no container on the run's network has.
    for address in [
        "postgres://u:p@127.0.0.1:54329/db",
        "postgres://u:p@some-other-run-database:5432/db",
    ] {
        assert!(database::reachable(address).is_err(), "{address}");
    }
    assert_eq!(database::reachable(&url), Ok(()));
    database::stop();
}

#[test]
fn the_line_that_starts_the_database_has_the_limits_of_every_contained_run_and_no_more() {
    let _rig = Rig::new("limits", WITH_POSTGRES);

    let line = database::sidecar_line(RUN, OWNER, WITH_POSTGRES);

    assert_eq!(database::holds_limits(&line), Ok(()), "{line:?}");
    let text = line.join(" ");
    for needed in [
        "--detach",
        "--init",
        "--cap-drop ALL",
        "--security-opt no-new-privileges",
        "--tmpfs /tmp:exec,size=1g",
        "--network heph-db-heph_wl_one",
    ] {
        assert!(text.contains(needed), "{needed}: {text}");
    }
    assert!(line.iter().any(|word| word == "--user"), "{text}");
    // Not on the limited network, so it has no path to the proxy and so none to the internet,
    // and no host directory, port or device.
    assert!(!text.contains("heph-run"), "{text}");
    assert!(!text.contains("HTTP_PROXY"), "{text}");
    assert!(
        !line
            .iter()
            .any(|word| word == "--mount" || word == "-v" || word == "--publish")
    );
    // The password is given by name, so that it is in no command line.
    assert!(
        text.contains("-e HEPH_DB_PASSWORD") && !text.contains("HEPH_DB_PASSWORD="),
        "{text}"
    );
}

#[test]
fn a_line_that_widens_a_limit_is_found_by_the_check() {
    // The planted violations: the line the database would be started with if a flag widened what
    // it can do, each added or taken out in turn.
    let _rig = Rig::new("planted", WITH_POSTGRES);
    let good = database::sidecar_line(RUN, OWNER, WITH_POSTGRES);
    let with = |extra: &[&str]| -> Vec<String> {
        let mut words = good.clone();
        let at = words
            .iter()
            .position(|word| word == "--init")
            .expect("--init")
            + 1;
        for (offset, word) in extra.iter().enumerate() {
            words.insert(at + offset, (*word).to_owned());
        }
        words
    };
    let without = |pair: &[&str]| -> Vec<String> {
        let mut words = good.clone();
        let at = words
            .windows(pair.len())
            .position(|window| window.iter().zip(pair).all(|(a, b)| a == b))
            .expect("a pair");
        words.drain(at..at + pair.len());
        words
    };
    let widened = [
        with(&["--privileged"]),
        with(&["--cap-add", "NET_ADMIN"]),
        with(&["--publish", "5432:5432"]),
        with(&["--network", "heph-run"]),
        with(&["--network", "host"]),
        with(&["--pid", "host"]),
        with(&["--user", "0:0"]),
        with(&["--mount", "type=bind,src=/,dst=/host"]),
        with(&["--volume", "/var/run/docker.sock:/var/run/docker.sock"]),
        without(&["--cap-drop", "ALL"]),
        without(&["--security-opt", "no-new-privileges"]),
        without(&["--user"]),
        without(&["--tmpfs", "/tmp:exec,size=1g"]),
        with(&["-e", "HEPH_DB_PASSWORD=hunter2"]),
    ];
    for line in widened {
        assert!(
            database::holds_limits(&line).is_err(),
            "not found: {line:?}"
        );
    }
}

#[test]
fn the_network_of_a_run_is_made_internal_and_labelled_for_the_sweep() {
    let rig = Rig::new("network", WITH_POSTGRES);
    rig.holds_postgres(WITH_POSTGRES);
    database::start(RUN, OWNER).expect("a database");

    let made = rig
        .calls()
        .into_iter()
        .find(|call| call.starts_with(&["network".to_owned(), "create".to_owned()]))
        .expect("a network was made");

    let text = made.join(" ");
    assert!(made.iter().any(|word| word == "--internal"), "{text}");
    assert!(
        text.contains(&format!("--label dev.hephaestium.run-database={OWNER}")),
        "{text}"
    );
    assert!(!made.iter().any(|word| word == "host"), "{text}");
    database::stop();
}
