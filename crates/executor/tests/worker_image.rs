//! What a run in a container needs of its image: the command check at a fixed path, of the same
//! release as the executor and for the image's architecture. It is asked once before the agent
//! starts, through the container module with nothing mounted, and a run whose image has none that
//! works is stopped with what to do and is never given a hook that would refuse everything.
//!
//! The container is a stand-in `docker` that runs what it is given after the image, with the
//! image's file path replaced by a program of the test's choosing. No real image or daemon is
//! used here; the proof against one is in the pull request.

mod common;

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use common::Scratch;
use executor::adapter::Adapter;
use executor::claude_code::ClaudeCode;
use executor::version::VERSION;
use executor::worker_image::judge;
use heph::container::Probed;

const IMAGE_FILE: &str = "/usr/local/bin/heph-hook";

fn probed(code: Option<i32>, stdout: &str, stderr: &str) -> Probed {
    Probed {
        code,
        stdout: stdout.to_owned(),
        stderr: stderr.to_owned(),
    }
}

fn said(probe: &Probed, architecture: Option<&str>) -> String {
    judge("my-image:1", Some(probe), architecture).expect_err("the image is refused")
}

#[test]
fn an_image_whose_hook_is_this_release_is_accepted() {
    let probe = probed(Some(0), &format!("heph-hook {VERSION}\n"), "");
    assert_eq!(judge("my-image:1", Some(&probe), Some("arm64")), Ok(()));
    assert_eq!(judge("my-image:1", None, None), Ok(()));
}

#[test]
fn an_image_with_no_hook_a_hook_that_cannot_run_or_one_of_another_release_is_refused_and_says_why()
{
    let named = |text: &str| {
        for needed in ["my-image:1", IMAGE_FILE] {
            assert!(text.contains(needed), "{needed} is not in: {text}");
        }
        assert!(text.contains("docs/isolation.md"), "{text}");
    };

    let missing = said(
        &probed(Some(127), "", "exec: no such file or directory"),
        Some("arm64"),
    );
    named(&missing);
    assert!(missing.contains("no such file"), "{missing}");

    let not_executable = said(&probed(Some(126), "", "permission denied"), Some("arm64"));
    named(&not_executable);
    assert!(
        not_executable.contains("not executable"),
        "{not_executable}"
    );

    let other_architecture = said(
        &probed(
            Some(255),
            "",
            "exec /usr/local/bin/heph-hook: exec format error",
        ),
        Some("amd64"),
    );
    named(&other_architecture);
    assert!(
        other_architecture.contains("another CPU architecture")
            && other_architecture.contains("amd64"),
        "{other_architecture}"
    );

    let other_version = said(&probed(Some(0), "heph-hook 9.9.9\n", ""), Some("arm64"));
    named(&other_version);
    assert!(
        other_version.contains("9.9.9") && other_version.contains(VERSION),
        "both versions are named: {other_version}"
    );

    let not_a_hook = said(&probed(Some(0), "something else\n", ""), Some("arm64"));
    named(&not_a_hook);
}

/// A `docker` that answers `image inspect` with `architecture`, and runs a `run`'s command after
/// the image with the image's file path replaced by `program` (a path, or a failure to say).
fn stand_in_docker(scratch: &Scratch, architecture: &str, program: &str) {
    let bin = scratch.path("bin");
    std::fs::create_dir_all(&bin).expect("a directory");
    let script = format!(
        r#"#!/bin/sh
if [ "$1" = image ]; then echo {architecture}; exit 0; fi
[ "$1" = run ] || exit 0
shift
while [ $# -gt 0 ]; do
  case "$1" in
    --user|--cap-drop|--security-opt|--tmpfs|--network|-e|--name|--workdir|--mount) shift 2;;
    my-image:1) shift; break;;
    *) shift;;
  esac
done
if [ "$1" = {IMAGE_FILE} ]; then shift; exec {program} "$@"; fi
exit 127
"#
    );
    let docker = bin.join("docker");
    std::fs::write(&docker, script).expect("a script");
    std::fs::set_permissions(&docker, std::fs::Permissions::from_mode(0o755)).expect("chmod");
}

fn prepared(scratch: &Scratch) -> std::io::Result<()> {
    ClaudeCode.prepare(
        &common::parsed_workload(|_| {}),
        &scratch.path("work/run-1"),
    )
}

#[test]
fn preparing_a_contained_run_asks_the_image_and_installs_its_hook_or_stops_before_the_agent() {
    let scratch = Scratch::new("worker-image");
    std::fs::create_dir_all(scratch.path("work")).expect("a directory");
    let path = format!(
        "{}:{}",
        scratch.path("bin").display(),
        std::env::var("PATH").expect("a PATH")
    );
    // SAFETY: the other tests of this binary read no environment variable, so no other thread
    // reads the environment while it is changed.
    unsafe { std::env::set_var("PATH", path) };
    heph::container::set(Some(heph::container::Spec {
        image: "my-image:1".to_owned(),
        network: None,
        proxy: None,
        mount: scratch.path("work"),
    }));
    let settings_file = scratch.path("work/run-1.claude-config/settings.json");

    // The image's hook is this release's: the run is prepared with the image's path.
    stand_in_docker(&scratch, "arm64", env!("CARGO_BIN_EXE_heph-hook"));
    prepared(&scratch).expect("an image with this release's hook is prepared");
    let text = std::fs::read_to_string(&settings_file).expect("settings");
    assert!(text.contains(IMAGE_FILE), "{text}");
    assert!(!text.contains("executor' hook"), "{text}");
    std::fs::remove_file(&settings_file).expect("to remove");

    // There is no hook at the path: the run is not prepared, and nothing is installed.
    stand_in_docker(&scratch, "arm64", "/nonexistent/heph-hook");
    let error = prepared(&scratch).expect_err("an image with no hook is refused");
    assert!(error.to_string().contains("my-image:1"), "{error}");
    assert!(error.to_string().contains(IMAGE_FILE), "{error}");
    assert!(!Path::new(&settings_file).exists(), "settings were left");

    // A hook of another release.
    let other = scratch.path("other-hook");
    std::fs::write(&other, "#!/bin/sh\necho heph-hook 9.9.9\n").expect("a script");
    std::fs::set_permissions(&other, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    stand_in_docker(&scratch, "arm64", &other.display().to_string());
    let error = prepared(&scratch).expect_err("another release is refused");
    assert!(error.to_string().contains("9.9.9"), "{error}");
    assert!(!Path::new(&settings_file).exists(), "settings were left");

    heph::container::set(None);
}
