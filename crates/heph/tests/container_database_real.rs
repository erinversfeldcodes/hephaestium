//! A contained run's database against the real Docker. It runs only where an image that holds
//! PostgreSQL and the programs `libnss-wrapper` needs is named (`HEPH_DATABASE_IMAGE`), because it
//! needs a Docker daemon; with none named it says so and passes. What it shows is what the stand-in
//! cannot: the server starts as the run's user under the run's real limits, a command of the run
//! connects to it with the address the run is given, nothing else can, and it is gone when the
//! run is.

use std::path::Path;
use std::process::Command;

use heph::container::{self, Spec};
use heph::container_database as database;

const OWNER: &str = "/real/runs";

fn docker(arguments: &[&str]) -> (bool, String) {
    let output = Command::new("docker")
        .args(arguments)
        .output()
        .expect("docker");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    (output.status.success(), text.trim().to_owned())
}

/// Run `script` in a container of the run, as one of its commands: the same line `wrap` makes.
fn command_of_the_run(script: &str, directory: &Path, url: Option<&str>) -> (bool, String) {
    let environment: Vec<(String, String)> = url
        .map(|url| vec![("DATABASE_URL".to_owned(), url.to_owned())])
        .unwrap_or_default();
    let words = container::wrap(
        &["sh".to_owned(), "-c".to_owned(), script.to_owned()],
        directory,
        &environment,
    );
    let mut command = Command::new(&words[0]);
    command.args(&words[1..]);
    for (name, value) in &environment {
        command.env(name, value);
    }
    let output = command.output().expect("a command");
    (
        output.status.success(),
        format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
        .trim()
        .to_owned(),
    )
}

const PSQL: &str =
    r#"bin=$(ls -d /usr/lib/postgresql/*/bin | sort -V | tail -n 1); PATH="$bin:$PATH"; "#;

#[test]
#[allow(clippy::too_many_lines, reason = "one run, shown step by step")]
fn a_real_image_serves_the_runs_database_under_the_runs_limits_and_it_is_gone_with_the_run() {
    let Some(image) = std::env::var_os("HEPH_DATABASE_IMAGE") else {
        eprintln!("HEPH_DATABASE_IMAGE names no image, so the real Docker was not asked");
        return;
    };
    let image = image.to_string_lossy().into_owned();
    let limited = format!("gzdb-limited-{}", std::process::id());
    let (made, why) = docker(&["network", "create", "--internal", &limited]);
    assert!(made, "{why}");
    // Where Docker can share it from: the system's temporary directory may not be.
    let work = std::env::var_os("HEPH_DATABASE_WORK")
        .map_or_else(std::env::temp_dir, std::path::PathBuf::from)
        .join(format!("gzdb-work-{}", std::process::id()));
    std::fs::create_dir_all(&work).expect("a directory");
    container::set(Some(Spec {
        image: image.clone(),
        network: Some(limited.clone()),
        proxy: Some("http://gzdb-proxy:3128".to_owned()),
        mount: work.clone(),
    }));
    let run = "heph_gzdb_real";
    let outcome = std::panic::catch_unwind(|| {
        let url = database::start(run, OWNER).expect("a database");
        println!(
            "the run is given DATABASE_URL = {}",
            url.replace(
                url.split(':')
                    .nth(2)
                    .unwrap_or("")
                    .split('@')
                    .next()
                    .unwrap_or(""),
                "<password>"
            )
        );

        // A command of the run, under the run's real limits, connects with that address.
        let (ok, said) = command_of_the_run(
            &format!("{PSQL} psql \"$DATABASE_URL\" -Atc 'select 1'"),
            &work,
            Some(&url),
        );
        println!("select 1 through DATABASE_URL, from a command of the run: {said}");
        assert!(ok && said == "1", "{said}");
        // The run's role makes databases of its own, as the tests that make one need, and is no
        // superuser.
        let (ok, said) = command_of_the_run(
            &format!(
                "{PSQL} psql \"$DATABASE_URL\" -At -c \"create database t1\" -c \"select rolsuper, rolcreatedb from pg_roles where rolname = current_user\""
            ),
            &work,
            Some(&url),
        );
        println!("the role (superuser, may create databases): {said}");
        assert!(ok && said.ends_with("f|t"), "{said}");
        // The data is in the capped temporary directory of the server's container.
        let (_, tmpfs) = docker(&["exec", &format!("heph-db-{run}"), "df", "-h", "/tmp"]);
        println!("the server's /tmp:\n{tmpfs}");

        // The server's container: the run's user, no capability, no new privilege, one network
        // that is internal, nothing published, nothing mounted.
        let (_, inspected) = docker(&[
            "inspect",
            "--format",
            "user={{.Config.User}} capdrop={{.HostConfig.CapDrop}} secopt={{.HostConfig.SecurityOpt}} network={{.HostConfig.NetworkMode}} privileged={{.HostConfig.Privileged}} ports={{.HostConfig.PortBindings}} binds={{.HostConfig.Binds}} tmpfs={{.HostConfig.Tmpfs}}",
            &format!("heph-db-{run}"),
        ]);
        println!("the server's container: {inspected}");
        assert!(inspected.contains("capdrop=[ALL]"), "{inspected}");
        assert!(inspected.contains("no-new-privileges"), "{inspected}");
        assert!(
            inspected.contains(&format!("network=heph-db-{run}")),
            "{inspected}"
        );
        assert!(inspected.contains("privileged=false"), "{inspected}");
        assert!(inspected.contains("ports=map[]"), "{inspected}");
        assert!(inspected.contains("binds=[]"), "{inspected}");
        assert!(!inspected.contains("user= "), "{inspected}");
        let (_, internal) = docker(&[
            "network",
            "inspect",
            "--format",
            "internal={{.Internal}}",
            &format!("heph-db-{run}"),
        ]);
        println!("the run's database network: {internal}");
        assert_eq!(internal, "internal=true");

        // A container that is not on the run's network cannot reach the server by its name.
        let other = Command::new("docker")
            .args([
                "run",
                "--rm",
                "--network",
                &limited,
                "--user",
                "12345:12345",
                "-e",
                "U",
                &image,
                "sh",
                "-c",
            ])
            .arg(format!(
                "{PSQL} PGCONNECT_TIMEOUT=5 psql \"$U\" -Atc 'select 1'"
            ))
            .env("U", &url)
            .output()
            .expect("docker");
        println!(
            "the same address from a container on the limited network only: exit {:?}: {}",
            other.status.code(),
            String::from_utf8_lossy(&other.stderr).trim()
        );
        assert!(!other.status.success());
        assert!(
            String::from_utf8_lossy(&other.stderr).contains("could not translate host name"),
            "it failed for the right reason: {}",
            String::from_utf8_lossy(&other.stderr)
        );
        // A command of the run has no route to the host or to the internet.
        let (ok, said) = command_of_the_run(
            "timeout 4 bash -c 'echo > /dev/tcp/1.1.1.1/443' 2>&1; echo exit=$?",
            &work,
            Some(&url),
        );
        println!("a command of the run connecting to 1.1.1.1:443: {said}");
        assert!(ok && !said.ends_with("exit=0"), "{said}");

        database::stop();
        let (_, left) = docker(&[
            "ps",
            "--all",
            "--filter",
            "name=heph-db-heph_gzdb",
            "--format",
            "{{.Names}}",
        ]);
        let (_, nets) = docker(&[
            "network",
            "ls",
            "--filter",
            "name=heph-db-heph_gzdb",
            "--format",
            "{{.Name}}",
        ]);
        println!("after stop, containers left: [{left}], networks left: [{nets}]");
        assert!(left.is_empty() && nets.is_empty(), "{left} {nets}");

        // A run that was killed leaves its database for the worker's sweep.
        database::start(run, OWNER).expect("a database");
        let (_, left) = docker(&[
            "ps",
            "--all",
            "--filter",
            "name=heph-db-heph_gzdb",
            "--format",
            "{{.Names}}",
        ]);
        println!("a killed run leaves: [{left}]");
        assert_eq!(left, format!("heph-db-{run}"));
        container::use_database_network(None);
        let dropped = database::drop_strays(OWNER, &[]);
        println!("the worker's sweep dropped: {dropped:?}");
        assert_eq!(dropped, [format!("heph-db-{run}")]);
        let (_, left) = docker(&[
            "ps",
            "--all",
            "--filter",
            "name=heph-db-heph_gzdb",
            "--format",
            "{{.Names}}",
        ]);
        assert!(left.is_empty(), "{left}");
    });
    database::stop();
    container::set(None);
    let _ = docker(&["network", "rm", &limited]);
    let _ = std::fs::remove_dir_all(&work);
    if let Err(failed) = outcome {
        std::panic::resume_unwind(failed);
    }
}
