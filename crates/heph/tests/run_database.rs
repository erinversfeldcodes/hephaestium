//! The Postgres of its own that runs are given databases on. Every test here starts a real
//! cluster in a directory it made and stops it again: nothing connects to any other server.
//! The Postgres server binaries must be installed; without them these fail, and do not pass
//! by doing nothing.

use std::path::PathBuf;
use std::process::Command;

use heph::run_database::{Given, NotGiven, Server, drop_strays, find_bin};

/// Remove a directory a test made, or may have left from an earlier process.
fn clear(directory: &std::path::Path) {
    // There being nothing to remove is the usual case, and what cannot be removed is in the
    // temporary directory, which the system clears.
    let _ = std::fs::remove_dir_all(directory);
}

struct Cluster {
    state: PathBuf,
    server: Server,
}

impl Cluster {
    fn new(name: &str) -> Self {
        let state = std::env::temp_dir().join(format!("heph-db-{name}-{}", std::process::id()));
        clear(&state);
        let bin = find_bin(|name| std::env::var(name).ok())
            .expect("the Postgres server binaries (pg_ctl, initdb, postgres) are installed");
        let server = Server::start(&bin, &state).expect("a cluster");
        Self { state, server }
    }

    /// What `psql` says to `sql` over the connection `url`, or its error.
    fn ask(&self, url: &str, sql: &str) -> Result<String, String> {
        let out = Command::new(self.server.bin().join("psql"))
            .args([
                "--no-psqlrc",
                "-v",
                "ON_ERROR_STOP=1",
                "-At",
                url,
                "-c",
                sql,
            ])
            .output()
            .expect("psql");
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
        }
    }
}

impl Drop for Cluster {
    fn drop(&mut self) {
        // A test may have stopped it already; the next line removes what it served from.
        let _ = self.server.stop();
        clear(&self.state);
    }
}

#[test]
fn a_run_can_use_its_own_database_and_cannot_connect_to_or_drop_anothers() {
    let cluster = Cluster::new("isolation");
    let mine = cluster.server.database("one-1111").expect("a database");
    let theirs = cluster.server.database("two-2222").expect("another");

    assert_eq!(
        cluster.ask(
            &mine.url,
            "create table t (n int); insert into t values (1); select count(*) from t"
        ),
        Ok("CREATE TABLE\nINSERT 0 1\n1".to_owned())
    );

    // My own role and password, their database.
    let (server_part, _) = mine
        .url
        .rsplit_once('/')
        .expect("a database in the address");
    let into_theirs = format!("{server_part}/{}", theirs.name);
    let refused = cluster
        .ask(&into_theirs, "select 1")
        .expect_err("connected to another run's database");
    assert!(refused.contains("permission denied"), "{refused}");

    let refused = cluster
        .ask(
            &mine.url,
            &format!("drop database \"{}\" with (force)", theirs.name),
        )
        .expect_err("dropped another run's database");
    assert!(refused.contains("must be owner"), "{refused}");
    assert_eq!(cluster.ask(&theirs.url, "select 1"), Ok("1".to_owned()));
}

#[test]
fn a_run_role_is_no_superuser_and_may_make_databases_of_its_own() {
    let cluster = Cluster::new("rights");
    let mine = cluster.server.database("one-1111").expect("a database");

    assert_eq!(
        cluster.ask(
            &mine.url,
            "select rolsuper, rolcreaterole, rolcreatedb from pg_roles where rolname = current_user"
        ),
        Ok("f|f|t".to_owned())
    );
    assert!(
        cluster
            .ask(&mine.url, "create database scratch_of_mine")
            .is_ok()
    );
    assert!(cluster.ask(&mine.url, "create role another").is_err());
}

#[test]
fn dropping_a_run_drops_every_database_it_owns_and_its_role_and_nothing_else() {
    let cluster = Cluster::new("drop");
    let mine = cluster.server.database("one-1111").expect("a database");
    let theirs = cluster.server.database("two-2222").expect("another");
    cluster
        .ask(&mine.url, "create database scratch_of_mine")
        .expect("made");

    cluster.server.drop_run(&mine.name).expect("dropped");

    assert_eq!(
        cluster.server.runs().expect("the runs"),
        vec![theirs.name.clone()]
    );
    assert_eq!(
        cluster.ask(
            &theirs.url,
            "select count(*) from pg_database where datname in ('scratch_of_mine') or datname like 'heph\\_one%'"
        ),
        Ok("0".to_owned())
    );
    assert!(
        cluster.ask(&mine.url, "select 1").is_err(),
        "the role is gone"
    );
    // Dropping what is not there is already done.
    cluster.server.drop_run(&mine.name).expect("again");
}

#[test]
fn only_a_name_the_cluster_gives_runs_can_be_dropped() {
    let cluster = Cluster::new("names");

    for name in [
        "postgres",
        "heph_admin",
        "hephaestium_dev",
        "heph_x\"; drop database postgres; --",
    ] {
        let refused = cluster.server.drop_run(name).expect_err("dropped");
        assert!(refused.contains("not a run's"), "{name}: {refused}");
    }
}

#[test]
fn the_same_run_given_a_database_again_starts_with_an_empty_one() {
    let cluster = Cluster::new("again");
    let first = cluster.server.database("one-1111").expect("a database");
    cluster
        .ask(&first.url, "create table t (n int)")
        .expect("made");

    let second = cluster.server.database("one-1111").expect("again");

    assert_eq!(second.name, first.name);
    assert_eq!(
        cluster.ask(
            &second.url,
            "select count(*) from pg_tables where tablename = 't'"
        ),
        Ok("0".to_owned())
    );
}

#[test]
fn starting_again_uses_the_cluster_that_is_running() {
    let cluster = Cluster::new("twice");
    let mine = cluster.server.database("one-1111").expect("a database");

    let again = Server::start(cluster.server.bin(), &cluster.state).expect("the same cluster");

    assert_eq!(again.runs().expect("the runs"), vec![mine.name]);
}

#[test]
fn a_connection_without_the_password_is_refused() {
    let cluster = Cluster::new("password");
    let mine = cluster.server.database("one-1111").expect("a database");
    let (_, host) = mine.url.split_once('@').expect("an address");

    let refused = cluster.ask(&format!("postgres://heph_admin:wrong@{host}"), "select 1");

    assert!(refused.is_err());
}

/// Whether a server is running on the cluster's data.
fn running(bin: &std::path::Path, state: &std::path::Path) -> bool {
    Command::new(bin.join("pg_ctl"))
        .arg("status")
        .arg("-D")
        .arg(state.join("data"))
        .output()
        .is_ok_and(|out| out.status.success())
}

#[test]
fn the_server_runs_only_while_a_run_holds_a_database_in_it() {
    let home = std::env::temp_dir().join(format!("heph-db-idle-{}", std::process::id()));
    clear(&home);
    let (runs, state) = (home.join("runs"), home.join("runs-postgres"));
    let bin = find_bin(|name| std::env::var(name).ok()).expect("the server binaries");
    let lookup = |name: &str| std::env::var(name).ok();

    let one = Given::to("one-1111", &runs, lookup).expect("a database");
    let two = Given::to("two-2222", &runs, lookup).expect("another");
    assert!(running(&bin, &state));

    drop(one);
    assert!(running(&bin, &state), "another run still holds one");
    drop(two);
    assert!(
        !running(&bin, &state),
        "nothing holds one, so nothing is left running"
    );

    clear(&home);
}

#[test]
fn only_the_databases_of_runs_that_are_over_are_dropped_and_others_are_named() {
    let home = std::env::temp_dir().join(format!("heph-db-strays-{}", std::process::id()));
    clear(&home);
    let (runs, state) = (home.join("runs"), home.join("runs-postgres"));
    let bin = find_bin(|name| std::env::var(name).ok()).expect("the server binaries");
    let lookup = |name: &str| std::env::var(name).ok();
    let server = Server::start(&bin, &state).expect("a cluster");

    // One run still going, which holds its directory; one that is over; and a database a
    // person made by hand, which no run owns.
    let going = "12-aaaaaaaa-1111-4222-8333-444455556666";
    let over = "13-bbbbbbbb-1111-4222-8333-444455556666";
    for name in [going, over] {
        std::fs::create_dir_all(runs.join("acme-widgets").join(name)).expect("a run");
    }
    let _held = heph::run_lock::hold(&runs.join("acme-widgets").join(going)).expect("held");
    let live = server
        .database("aaaaaaaa-1111-4222-8333-444455556666")
        .expect("the going run's");
    server
        .database("bbbbbbbb-1111-4222-8333-444455556666")
        .expect("the ended run's");
    // With the cluster's own password, which is all a person has to do it with.
    let password = std::fs::read_to_string(state.join("admin.password")).expect("a password");
    let port = std::fs::read_to_string(state.join("port")).expect("a port");
    let made = Command::new(bin.join("psql"))
        .args([
            "-h",
            "127.0.0.1",
            "-p",
            port.trim(),
            "-U",
            "heph_admin",
            "-d",
            "postgres",
        ])
        .args(["-c", "create database hephaestium_test47"])
        .env("PGPASSWORD", password.trim())
        .output()
        .expect("psql");
    assert!(made.status.success(), "{made:?}");

    let swept = drop_strays(&runs, lookup).expect("swept");

    assert_eq!(
        swept.dropped,
        vec!["heph_bbbbbbbb_1111_4222_8333_444455556666"]
    );
    assert_eq!(swept.left_alone, vec!["hephaestium_test47"]);
    assert_eq!(server.runs().expect("the runs"), vec![live.name]);
    // The assertions are done: a server that will not stop is the system's to end.
    let _ = server.stop();
    clear(&home);
}

/// Run a statement as the cluster's superuser, which is all a test has to make a role that no
/// run is ever given.
fn as_admin(cluster: &Cluster, sql: &str) {
    let password = std::fs::read_to_string(cluster.state.join("admin.password")).expect("password");
    let port = std::fs::read_to_string(cluster.state.join("port")).expect("a port");
    let made = Command::new(cluster.server.bin().join("psql"))
        .args([
            "-h",
            "127.0.0.1",
            "-p",
            port.trim(),
            "-U",
            "heph_admin",
            "-d",
            "postgres",
        ])
        .args(["-v", "ON_ERROR_STOP=1", "-c", sql])
        .env("PGPASSWORD", password.trim())
        .output()
        .expect("psql");
    assert!(made.status.success(), "{made:?}");
}

#[test]
fn a_role_that_could_drop_a_database_it_did_not_make_is_refused() {
    let cluster = Cluster::new("refused");
    let ordinary = cluster.server.database("one-1111").expect("a database");
    let other = cluster.server.database("two-2222").expect("another");
    assert_eq!(
        cluster.server.refuse_if_able_to_drop_others(&ordinary.name),
        Ok(())
    );

    as_admin(&cluster, "create role heph_super superuser");
    as_admin(&cluster, "create role heph_member nosuperuser");
    as_admin(
        &cluster,
        &format!("grant \"{}\" to heph_member", other.name),
    );

    for name in ["heph_super", "heph_member"] {
        let refused = cluster
            .server
            .refuse_if_able_to_drop_others(name)
            .expect_err(name);
        assert!(
            matches!(&refused, NotGiven::Unsafe(why) if why.contains("is not given it")),
            "{name}: {refused}"
        );
    }
}

#[test]
fn two_runs_directories_beside_each_other_do_not_share_a_server() {
    let home = std::env::temp_dir().join(format!("heph-db-beside-{}", std::process::id()));
    clear(&home);
    let (first, second) = (home.join("first"), home.join("second"));
    for runs in [&first, &second] {
        std::fs::create_dir_all(runs).expect("a runs directory");
    }
    let lookup = |name: &str| std::env::var(name).ok();
    let live =
        heph::run_database::Given::to("aaaaaaaa-1111-4222-8333-444455556666", &first, lookup)
            .expect("a database");
    // The second has a server of its own to sweep, which a run of its own has left.
    let other =
        heph::run_database::Given::to("bbbbbbbb-1111-4222-8333-444455556666", &second, lookup)
            .expect("another");

    let swept = drop_strays(&second, lookup).expect("swept");

    assert!(
        !swept.dropped.iter().any(|name| name.contains("aaaaaaaa")),
        "the first worker's live database was dropped: {swept:?}"
    );
    drop(other);
    drop(live);
    clear(&home);
}

#[test]
fn a_cluster_whose_making_did_not_finish_is_made_again() {
    use std::os::unix::fs::PermissionsExt as _;
    let home = std::env::temp_dir().join(format!("heph-db-half-{}", std::process::id()));
    clear(&home);
    let (state, broken) = (home.join("runs-postgres"), home.join("bin"));
    std::fs::create_dir_all(&broken).expect("a directory");
    let real = find_bin(|name| std::env::var(name).ok()).expect("the server binaries");
    // An `initdb` killed part of the way: it has written the file that names the version.
    let initdb = broken.join("initdb");
    std::fs::write(
        &initdb,
        "#!/bin/sh\nfor a in \"$@\"; do last=\"$a\"; done\nmkdir -p \"$last\" && echo 18 > \"$last/PG_VERSION\"\nexit 137\n",
    )
    .expect("a script");
    std::fs::set_permissions(&initdb, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    for name in ["pg_ctl", "postgres", "psql"] {
        std::os::unix::fs::symlink(real.join(name), broken.join(name)).expect("a link");
    }
    Server::start(&broken, &state).expect_err("it was not made");

    let server = Server::start(&real, &state).expect("made again");

    server
        .database("cccccccc-1111-4222-8333-444455556666")
        .expect("a database");
    let _ = server.stop();
    clear(&home);
}

#[test]
fn the_postgres_the_tests_start_is_the_major_version_the_flake_pins_and_production_runs() {
    let flake = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../flake.nix"))
        .expect("the flake");
    let pinned: String = flake
        .split("pkgs.postgresql_")
        .nth(1)
        .expect("the flake pins a Postgres")
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();

    let bin = find_bin(|name| std::env::var(name).ok()).expect("the server binaries");
    let said = Command::new(bin.join("postgres"))
        .arg("--version")
        .output()
        .expect("postgres runs");
    let said = String::from_utf8_lossy(&said.stdout).into_owned();

    // The CI jobs and a developer's shell take the programs from the flake; a machine that has
    // set none of that may find another, and is told so.
    if std::env::var_os(heph::run_database::BIN_VARIABLE).is_some() {
        assert!(
            said.contains(&format!("(PostgreSQL) {pinned}.")),
            "the flake pins Postgres {pinned}, and the programs the tests start say {said:?}"
        );
    } else {
        eprintln!(
            "not checked: no {} is set; found {said:?}",
            heph::run_database::BIN_VARIABLE
        );
    }
}
