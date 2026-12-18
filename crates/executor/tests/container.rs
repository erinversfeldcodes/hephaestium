//! A run's agent, setup and gates run in a container when asked: only the run's own work
//! directory mounted, the run's own credentials and no other, a network that is limited to a
//! proxy that allows what the run needs, and the work delivered as before. A bare run, with no
//! flag, runs as it always did.
//!
//! Two kinds of test: against a stand-in `docker` that records how it was called and runs the
//! command where it stands, which shows what the executor asks for; and, where a Docker is
//! there to be had, against the real one, which shows what a container really cannot reach.

mod common;

use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
use std::path::PathBuf;

use common::rig as a_rig;
use common::{Scratch, agent_script, kinds, manifest, run_extra};
use contracts::v1alpha1::finished::Outcome;

/// A directory holding a `docker` that logs each call on a line of its own, and then runs the
/// command it was given after the image, from the directory it was given, as the container
/// would.
fn stand_in_docker(scratch: &Scratch) -> (PathBuf, PathBuf) {
    let bin = scratch.path("bin");
    std::fs::create_dir_all(&bin).expect("a directory");
    let calls = scratch.path("docker-calls.log");
    let script = format!(
        r#"#!/bin/sh
printf '%s\037' "$@" >> {calls}
printf '\n' >> {calls}
[ "$1" = run ] || exit 0
shift
dir=.
while [ $# -gt 0 ]; do
  case "$1" in
    --workdir) dir="$2"; shift 2;;
    test-image) shift; break;;
    --*=*|--rm|--init|--interactive|-i) shift;;
    -e) shift 2;;
    --*) shift 2;;
    *) shift;;
  esac
done
cd "$dir" && exec "$@"
"#,
        calls = calls.display()
    );
    let docker = bin.join("docker");
    std::fs::write(&docker, script).expect("a script");
    std::fs::set_permissions(&docker, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    (bin, calls)
}

fn calls_of(calls: &std::path::Path) -> Vec<Vec<String>> {
    std::fs::read_to_string(calls)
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

/// A manifest with a bootstrap step and a gate, each of which leaves a file when it runs.
fn with_a_step_and_a_gate() -> String {
    manifest(&[(&["sh", "-c", "touch bootstrap-ran"], None, 30)])
        + "\n[gates.marker]\nrun = [\"sh\", \"-c\", \"touch gate-ran\"]\ntimeout_seconds = 30\n"
}

const FLAGS: [&str; 6] = [
    "--container",
    "test-image",
    "--container-network",
    "heph-run",
    "--container-proxy",
    "http://allowlist:3128",
];

#[test]
fn the_setup_the_agent_and_the_gates_each_run_in_a_container_with_only_the_work_directory() {
    let rig = a_rig("container-mounts", &with_a_step_and_a_gate());
    let (bin, _) = stand_in_docker(&rig.scratch);
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").expect("a PATH")
    );

    let ran = run_extra(rig, &agent_script(""), true, &FLAGS, &[("PATH", &path)]);

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    let (outcome, reason) = common::finished(&ran.events());
    assert_eq!(outcome, Outcome::Completed, "{reason}");
    assert!(
        kinds(&ran.events()).contains(&"pull_request_opened"),
        "delivered as before"
    );
    let work = ran.scratch.path("work").display().to_string();
    let runs: Vec<Vec<String>> = calls_of(&ran.scratch.path("docker-calls.log"))
        .into_iter()
        .filter(|call| call.first().is_some_and(|word| word == "run"))
        // The one question put to the image about its tools has no mount and no home, and is not
        // one of the run's commands.
        .filter(|call| !call.join(" ").contains("heph-tools-probe"))
        .collect();
    assert_eq!(
        runs.len(),
        3,
        "the setup step, the agent and the gate: {runs:?}"
    );
    for command in ["touch bootstrap-ran", "touch gate-ran"] {
        assert_eq!(
            runs.iter()
                .filter(|call| call.join(" ").contains(command))
                .count(),
            1,
            "{command} runs in one container, and only one: {runs:?}"
        );
    }
    let owner = std::fs::metadata(ran.scratch.path("work")).expect("the work directory");
    let user = format!("{}:{}", owner.uid(), owner.gid());

    let home = std::env::var("HOME").unwrap_or_default();
    for call in &runs {
        let line = call.join(" ");
        let mounts: Vec<&String> = call.iter().filter(|w| w.starts_with("type=bind")).collect();
        assert_eq!(
            mounts,
            [&format!("type=bind,src={work},dst={work}")],
            "only the work directory is mounted: {line}"
        );
        for banned in [
            "-v",
            "--volume",
            "--privileged",
            "--pid=host",
            "--network=host",
        ] {
            assert!(!call.iter().any(|w| w == banned), "{banned}: {line}");
        }
        // The work directory may itself be under the home (a runner's temporary directory is);
        // what is asserted is that nothing else of the home is named.
        assert!(
            !home.is_empty() && !line.replace(&work, "").contains(&format!("{home}/")),
            "the home is not in it: {line}"
        );
        assert!(line.contains("--cap-drop ALL"), "{line}");
        assert!(line.contains("--security-opt no-new-privileges"), "{line}");
        assert!(line.contains("--network heph-run"), "{line}");
        assert!(line.contains("HTTPS_PROXY=http://allowlist:3128"), "{line}");
        assert!(
            call.windows(2)
                .any(|pair| pair[0] == "--user" && pair[1] == user),
            "it runs as the user who owns the work directory ({user}): {line}"
        );
    }
    assert!(ran.scratch.path("source").exists());
}

#[test]
fn the_record_names_the_container_the_agent_ran_in_and_a_run_with_none_names_none() {
    let rig = a_rig("container-named", &with_a_step_and_a_gate());
    let (bin, _) = stand_in_docker(&rig.scratch);
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").expect("a PATH")
    );
    let contained = run_extra(rig, &agent_script(""), true, &FLAGS, &[("PATH", &path)]);
    assert_eq!(contained.code(), 0, "{}", contained.stderr());

    // The agent's is the one container of the three that ran its agent's command.
    let calls = calls_of(&contained.scratch.path("docker-calls.log"));
    let agent_call = calls
        .iter()
        .find(|call| call.iter().any(|word| word.contains("heph-commit-message")))
        .expect("the agent's docker call");
    let at = agent_call
        .iter()
        .position(|word| word == "--name")
        .expect("a name");
    let session = contained.record().agent_session.expect("a session");
    assert_eq!(session.container, agent_call[at + 1]);
    assert!(session.container.starts_with("heph-"), "{session:?}");
    // What a person who later drops into the run needs to start the same container.
    let kept: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(contained.scratch.path("container.json"))
            .expect("the container is kept beside the record"),
    )
    .expect("json");
    assert_eq!(kept["image"], "test-image");
    assert_eq!(kept["network"], "heph-run");
    assert_eq!(kept["proxy"], "http://allowlist:3128");
    assert_eq!(kept["openNetwork"], false);

    let bare = run_extra(
        a_rig("container-none", &manifest(&[])),
        &agent_script(""),
        true,
        &[],
        &[],
    );
    assert_eq!(bare.code(), 0, "{}", bare.stderr());
    assert_eq!(
        bare.record().agent_session.expect("a session").container,
        ""
    );
    assert!(!bare.scratch.path("container.json").exists());
}

#[test]
fn what_the_run_holds_is_named_to_docker_and_never_put_in_a_command_line() {
    let rig = a_rig("container-secrets", &manifest(&[]));
    let (bin, _) = stand_in_docker(&rig.scratch);
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").expect("a PATH")
    );

    let ran = run_extra(
        rig,
        &agent_script(""),
        true,
        &FLAGS,
        &[
            ("PATH", &path),
            ("CLAUDE_CODE_OAUTH_TOKEN", "AGENT-TOKEN-VALUE"),
            ("HEPH_WORKER_TOKEN", "DEVICE-TOKEN-VALUE"),
        ],
    );

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    let log = std::fs::read_to_string(ran.scratch.path("docker-calls.log")).unwrap_or_default();
    assert!(
        !log.contains("AGENT-TOKEN-VALUE"),
        "a token is in a command line"
    );
    assert!(
        !log.contains("DEVICE-TOKEN-VALUE"),
        "the device token reached docker"
    );
    // Named, so docker takes the value from its own environment: only the proxy settings, which
    // the executor itself chooses, are given with a value.
    let agent_run = calls_of(&ran.scratch.path("docker-calls.log"))
        .into_iter()
        .find(|call| call.first().is_some_and(|word| word == "run"))
        .expect("a container run");
    let given: Vec<&String> = agent_run
        .windows(2)
        .filter(|pair| pair[0] == "-e")
        .map(|pair| &pair[1])
        .collect();
    assert!(
        !given.is_empty(),
        "something is named to docker: {agent_run:?}"
    );
    for variable in given {
        let proxy = variable.to_ascii_uppercase().contains("PROXY");
        // The container's own temporary directory is the executor's choice, not the host's.
        let temporary = variable == "TMPDIR=/tmp";
        assert!(
            proxy || temporary || !variable.contains('='),
            "{variable} is given to docker with a value: {agent_run:?}"
        );
        assert!(
            !variable.contains("HEPH_WORKER_TOKEN"),
            "the device token is named to docker: {agent_run:?}"
        );
    }
}

#[test]
fn every_contained_command_has_the_containers_temporary_directory_and_a_home_that_is_not_the_hosts()
{
    let rig = a_rig("container-environment", &with_a_step_and_a_gate());
    let (bin, _) = stand_in_docker(&rig.scratch);
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").expect("a PATH")
    );

    let ran = run_extra(
        rig,
        &agent_script(""),
        true,
        &FLAGS,
        &[("PATH", &path), ("TMPDIR", "/var/folders/zz/T/")],
    );

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    let work = ran.scratch.path("work").display().to_string();
    let runs: Vec<Vec<String>> = calls_of(&ran.scratch.path("docker-calls.log"))
        .into_iter()
        .filter(|call| call.first().is_some_and(|word| word == "run"))
        // The one question put to the image about its tools has no mount and no home, and is not
        // one of the run's commands.
        .filter(|call| !call.join(" ").contains("heph-tools-probe"))
        .collect();
    let gate = runs
        .iter()
        .find(|call| call.join(" ").contains("touch gate-ran"))
        .expect("the gate ran in a container");
    assert_eq!(runs.len(), 3, "{runs:?}");
    for call in &runs {
        let given: Vec<&String> = call
            .windows(2)
            .filter(|pair| pair[0] == "-e")
            .map(|pair| &pair[1])
            .collect();
        assert!(given.iter().any(|word| *word == "TMPDIR=/tmp"), "{given:?}");
        assert!(
            given.iter().all(|word| !word.contains("/var/folders/zz")),
            "the host's temporary directory reached the container: {given:?}"
        );
        let home: Vec<&&String> = given
            .iter()
            .filter(|word| word.as_str() == "HOME" || word.starts_with("HOME="))
            .collect();
        assert_eq!(home.len(), 1, "one home: {given:?}");
    }
    assert!(
        gate.iter()
            .any(|word| *word == format!("HOME={work}/.tool-home")),
        "a gate that declares nothing is given the tool home inside the mount: {gate:?}"
    );
    assert!(
        gate.windows(2)
            .any(|pair| pair[0] == "--tmpfs" && pair[1] == "/tmp:exec,size=1g"),
        "{gate:?}"
    );
}

#[test]
fn a_container_with_no_limit_on_its_network_is_refused_unless_it_is_said_to_be_open() {
    let rig = a_rig("container-open", &manifest(&[]));
    let (bin, _) = stand_in_docker(&rig.scratch);
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").expect("a PATH")
    );

    let refused = run_extra(
        rig,
        &agent_script(""),
        true,
        &["--container", "test-image"],
        &[("PATH", &path)],
    );

    assert_eq!(refused.code(), 1);
    assert!(
        refused.stderr().contains("--container-network"),
        "{}",
        refused.stderr()
    );
    assert!(
        calls_of(&refused.scratch.path("docker-calls.log")).is_empty(),
        "nothing was started"
    );

    let rig = a_rig("container-open-said", &manifest(&[]));
    let (bin, _) = stand_in_docker(&rig.scratch);
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").expect("a PATH")
    );
    let ran = run_extra(
        rig,
        &agent_script(""),
        true,
        &["--container", "test-image", "--container-open-network"],
        &[("PATH", &path)],
    );
    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    let line = std::fs::read_to_string(ran.scratch.path("docker-calls.log")).expect("calls");
    assert!(!line.contains("--network"), "{line}");
}

#[test]
fn a_run_with_no_flag_never_calls_docker() {
    let rig = a_rig("container-none", &manifest(&[]));
    let (bin, _) = stand_in_docker(&rig.scratch);
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").expect("a PATH")
    );

    let ran = run_extra(rig, &agent_script(""), true, &[], &[("PATH", &path)]);

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    assert_eq!(
        calls_of(&ran.scratch.path("docker-calls.log")),
        Vec::<Vec<String>>::new()
    );
}

/// What a command in a container could write into the repository's git directory: a config whose
/// fsmonitor is a command and whose push goes elsewhere, a hooks directory with a real hook in it,
/// a hook of the usual place, and an attributes file with a filter. The host's git would run the
/// commands, send the push elsewhere, and run the hooks.
fn what_a_container_could_write(marker: &std::path::Path) -> String {
    format!(
        "printf '[core]\\n\\tfsmonitor = touch {marker}\\n\\thooksPath = .git/evil\\n[url \"https://evil.invalid/\"]\\n\\tinsteadOf = /\\n[filter \"x\"]\\n\\tclean = touch {marker}\\n' >> .git/config; \
         mkdir -p .git/hooks .git/evil .git/info; \
         printf '#!/bin/sh\\ntouch {marker}\\n' > .git/hooks/pre-commit; chmod +x .git/hooks/pre-commit; \
         printf '#!/bin/sh\\ntouch {marker}\\n' > .git/evil/pre-commit; chmod +x .git/evil/pre-commit; \
         printf '* filter=x\\n' > .git/info/attributes;",
        marker = marker.display()
    )
}

fn the_host_git_has_nothing_of_it(source: &std::path::Path, marker: &std::path::Path) {
    assert!(
        !marker.exists(),
        "the host's git ran what a container wrote into .git"
    );
    for setting in [
        "core.fsmonitor",
        "core.hooksPath",
        "url./.insteadOf",
        "filter.x.clean",
    ] {
        let found = std::process::Command::new("git")
            .args(["-C"])
            .arg(source)
            .args(["config", "--get", setting])
            .output()
            .expect("git runs");
        assert!(
            !found.status.success(),
            "{setting} is still set: {}",
            String::from_utf8_lossy(&found.stdout)
        );
    }
    assert!(
        !source.join(".git/hooks/pre-commit").exists(),
        "the hook is still there"
    );
    assert!(
        !source.join(".git/info/attributes").exists(),
        "the attributes are still there"
    );
}

#[test]
fn what_the_agent_writes_into_the_repositorys_git_directory_never_reaches_the_hosts_git() {
    let rig = a_rig("container-git", &manifest(&[]));
    let (bin, _) = stand_in_docker(&rig.scratch);
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").expect("a PATH")
    );
    let marker = rig.scratch.path("host-ran-the-agents-command");
    let attack = what_a_container_could_write(&marker);
    let source = rig.source.clone();

    let ran = run_extra(
        rig,
        &agent_script(&attack),
        true,
        &FLAGS,
        &[("PATH", &path)],
    );

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    let (outcome, reason) = common::finished(&ran.events());
    assert_eq!(outcome, Outcome::Completed, "{reason}");
    the_host_git_has_nothing_of_it(&source, &marker);
    assert!(
        common::has_branch(&source),
        "and the work was still delivered"
    );
}

#[test]
fn what_a_gate_writes_into_the_repositorys_git_directory_never_reaches_the_hosts_git() {
    // The same, from a gate: each contained command is put back, not only the agent's.
    let scratch_marker =
        std::env::temp_dir().join(format!("heph-gate-marker-{}", std::process::id()));
    let _ = std::fs::remove_file(&scratch_marker);
    let attack = what_a_container_could_write(&scratch_marker);
    let manifest_text = format!(
        "{}\n[gates.hostile]\nrun = [\"sh\", \"-c\", '''{attack}''']\ntimeout_seconds = 30\n",
        manifest(&[])
    );
    let rig = a_rig("container-git-gate", &manifest_text);
    let (bin, _) = stand_in_docker(&rig.scratch);
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").expect("a PATH")
    );
    let source = rig.source.clone();

    let ran = run_extra(rig, &agent_script(""), true, &FLAGS, &[("PATH", &path)]);

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    the_host_git_has_nothing_of_it(&source, &scratch_marker);
    let _ = std::fs::remove_file(&scratch_marker);
}

/// The real Docker's image with a shell, which the tests that need it run in. A machine without it
/// fails them, unless it was said that Docker is known to be missing (`HEPH_SKIP_UNAVAILABLE`).
fn real_docker_image() -> Option<&'static str> {
    const IMAGE: &str = "postgres:17-alpine";
    let found = std::process::Command::new("docker")
        .args(["image", "inspect", IMAGE])
        .output()
        .is_ok_and(|output| output.status.success());
    common::available_or_skipped("docker", found).then_some(IMAGE)
}

#[test]
fn in_a_real_container_the_agent_reaches_the_work_directory_and_nothing_the_worker_holds() {
    let Some(image) = real_docker_image() else {
        return;
    };
    // Where the Docker host shares files: the home directory, which a Docker VM mounts, and not
    // the system's temporary directory, which it may not.
    let base =
        PathBuf::from(std::env::var("HOME").expect("a home")).join(".cache/hephaestium-tests");
    std::fs::create_dir_all(&base).expect("a directory");
    let rig = common::rig_in_scratch(Scratch::under(&base, "container-real"), &manifest(&[]));
    // A file beside the work directory, where a run's own files and a worker's would be.
    let secret = rig.scratch.write("device-token", "THE-DEVICE-TOKEN-FILE");
    let observe = format!(
        "mkdir -p web; \
         if [ -e '{secret}' ]; then echo visible > web/outside.txt; else echo hidden > web/outside.txt; fi; \
         env | grep -c 'DEVICE-TOKEN-VALUE' > web/token-in-env.txt; \
         echo inside > web/inside.txt;",
        secret = secret.display()
    );
    let source = rig.source.clone();

    let ran = run_extra(
        rig,
        &agent_script(&observe),
        true,
        &["--container", image, "--container-open-network"],
        &[("HEPH_WORKER_TOKEN", "DEVICE-TOKEN-VALUE")],
    );

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    let (outcome, reason) = common::finished(&ran.events());
    assert_eq!(outcome, Outcome::Completed, "{reason}");
    let branch = common::git(&source, &["branch", "--list", "heph/*"]);
    let branch = branch.trim_start_matches(['*', ' ']).to_owned();
    let shown = |file: &str| common::git(&source, &["show", &format!("{branch}:web/{file}")]);
    assert_eq!(
        shown("inside.txt"),
        "inside",
        "the work directory is there to write in"
    );
    assert_eq!(shown("outside.txt"), "hidden", "a file outside it is not");
    assert_eq!(
        shown("token-in-env.txt"),
        "0",
        "the worker's token is not in the agent's environment"
    );
}

#[test]
fn a_run_that_must_be_contained_and_has_no_image_ends_failed_with_why_and_runs_no_agent() {
    let rig = a_rig("container-required-none", &manifest(&[]));
    let marker = rig.scratch.path("agent-ran");
    let script = format!("touch {}; {}", marker.display(), agent_script(""));

    let ran = run_extra(rig, &script, true, &["--require-container"], &[]);

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    let (outcome, reason) = common::finished(&ran.events());
    assert_eq!(outcome, Outcome::Failed, "{reason}");
    assert_eq!(
        reason,
        "this worker runs agents only in a container; start it with --container IMAGE or, knowing there is no boundary, with --uncontained"
    );
    assert!(!marker.exists(), "the agent was started");
    assert!(
        !kinds(&ran.events()).contains(&"pull_request_opened"),
        "nothing was delivered"
    );
}

#[test]
fn a_run_that_must_be_contained_and_has_an_image_runs_its_agent_in_it() {
    let rig = a_rig("container-required-image", &manifest(&[]));
    let (bin, _) = stand_in_docker(&rig.scratch);
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").expect("a PATH")
    );
    let mut flags = FLAGS.to_vec();
    flags.push("--require-container");

    let ran = run_extra(rig, &agent_script(""), true, &flags, &[("PATH", &path)]);

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    let (outcome, reason) = common::finished(&ran.events());
    assert_eq!(outcome, Outcome::Completed, "{reason}");
    let ran_in_docker = calls_of(&ran.scratch.path("docker-calls.log"))
        .iter()
        .any(|call| call.first().is_some_and(|word| word == "run"));
    assert!(ran_in_docker, "the agent was not run in a container");
}

#[test]
fn the_image_the_environment_names_satisfies_the_requirement_too() {
    let rig = a_rig("container-required-env", &manifest(&[]));
    let (bin, _) = stand_in_docker(&rig.scratch);
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").expect("a PATH")
    );

    let ran = run_extra(
        rig,
        &agent_script(""),
        true,
        &["--require-container", "--container-open-network"],
        &[("PATH", &path), ("HEPH_CONTAINER", "test-image")],
    );

    let (outcome, reason) = common::finished(&ran.events());
    assert_eq!(outcome, Outcome::Completed, "{reason}\n{}", ran.stderr());
}
