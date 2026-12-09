//! The command check in a real worker image, through the real Docker. It runs only where an image
//! that holds `/usr/local/bin/heph-hook` of this build is named (`HEPH_WORKER_IMAGE`), because it
//! needs a Docker daemon and a binary built for the image's architecture; with none named it says
//! so and passes. What it shows is the version check through `prepare` and the hook's answers
//! to sample calls inside the container, with no model and no runtime.

mod common;

use std::io::Write as _;
use std::process::{Command, Stdio};

use common::Scratch;
use executor::adapter::Adapter;
use executor::claude_code::ClaudeCode;
use serde_json::{Value, json};

#[test]
fn the_check_in_a_real_image_is_asked_for_its_version_and_refuses_inside_the_container() {
    let Some(image) = std::env::var_os("HEPH_WORKER_IMAGE") else {
        eprintln!("HEPH_WORKER_IMAGE names no image, so the real image was not asked");
        return;
    };
    let image = image.to_string_lossy().into_owned();
    let scratch = Scratch::new("worker-image-real");
    std::fs::create_dir_all(scratch.path("work")).expect("a directory");
    heph::container::set(Some(heph::container::Spec {
        image: image.clone(),
        network: None,
        proxy: None,
        mount: scratch.path("work"),
    }));
    let workload = common::parsed_workload(|_| {});
    let prepared = ClaudeCode.prepare(&workload, &scratch.path("work/run-1"));
    heph::container::set(None);
    prepared.expect("an image holding this build's check is prepared");

    let text = std::fs::read_to_string(scratch.path("work/run-1.claude-config/settings.json"))
        .expect("settings");
    let settings: Value = serde_json::from_str(&text).expect("JSON");
    let command = settings["hooks"]["PreToolUse"][0]["hooks"][0]["command"]
        .as_str()
        .expect("a command");
    assert!(
        command.starts_with("'/usr/local/bin/heph-hook' --deny "),
        "{command}"
    );

    // The settings' own command, as the runtime would run it, in the image: with the run's limits.
    let ask = |tool_command: &str| {
        let call = json!({"tool_name": "Bash", "tool_input": {"command": tool_command}});
        let mut child = Command::new("docker")
            .args([
                "run",
                "--rm",
                "-i",
                "--cap-drop",
                "ALL",
                "--security-opt",
                "no-new-privileges",
            ])
            .args(["--user", "1000:1000", &image, "sh", "-c", command])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("docker");
        child
            .stdin
            .take()
            .expect("stdin")
            .write_all(call.to_string().as_bytes())
            .expect("to write");
        let output = child.wait_with_output().expect("to finish");
        (
            output.status.code(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
        )
    };
    let (code, said) = ask("sh -c 'yes | head -c 5'");
    assert_eq!(code, Some(2), "{said}");
    assert!(said.contains("deny list"), "{said}");
    let (code, said) = ask("/usr/bin/yes");
    assert_eq!(code, Some(2), "{said}");
    assert_eq!(ask("ls").0, Some(0));
}

#[test]
fn an_image_that_cannot_run_the_check_stops_the_run_before_the_agent_with_what_to_do() {
    let Some(image) = std::env::var_os("HEPH_WORKER_IMAGE_REFUSED") else {
        eprintln!("HEPH_WORKER_IMAGE_REFUSED names no image, so the real image was not asked");
        return;
    };
    let image = image.to_string_lossy().into_owned();
    let scratch = Scratch::new("worker-image-real-refused");
    std::fs::create_dir_all(scratch.path("work")).expect("a directory");
    heph::container::set(Some(heph::container::Spec {
        image: image.clone(),
        network: None,
        proxy: None,
        mount: scratch.path("work"),
    }));
    let prepared = ClaudeCode.prepare(
        &common::parsed_workload(|_| {}),
        &scratch.path("work/run-1"),
    );
    heph::container::set(None);
    let error = prepared.expect_err("the image is refused");
    eprintln!("{error}");
    assert!(error.to_string().contains(&image), "{error}");
    assert!(
        !scratch
            .path("work/run-1.claude-config/settings.json")
            .exists(),
        "settings were left"
    );
}
