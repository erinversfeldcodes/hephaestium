//! A repository's stack, started to prove a change by using it: started, reached, driven by
//! one journey, its evidence kept, and stopped whatever happened, inside the time it was given.
//! The stack is stood in for by scripts that leave marks in a directory; what is shown is the
//! sequence and the bounds, not that a real stack or browser would behave.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use executor::stack::{self, Ran};
use heph::manifest::Manifest;
use heph::process::{Go, Tail, Tick};
use serde_json::Value;

struct Place(std::path::PathBuf);

impl Place {
    fn new(name: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let directory = std::env::temp_dir().join(format!(
            "executor-stack-{name}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).expect("a workspace");
        Self(directory)
    }

    fn marks(&self) -> String {
        std::fs::read_to_string(self.0.join("marks")).unwrap_or_default()
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A manifest whose stack is made of these four commands, each a shell line.
fn manifest(start: &str, ready: &str, journey: &str, stop: &str, extra: &str) -> Manifest {
    let text = format!(
        r#"
schema_version = 0
[components.app]
root = "."
paths = ["**"]

[stack]
start = ["sh", "-c", {start:?}]
ready = ["sh", "-c", {ready:?}]
ready_timeout_seconds = 3
stop = ["sh", "-c", {stop:?}]
timeout_seconds = 5
{extra}

[stack.journey]
run = ["sh", "-c", {journey:?}]
timeout_seconds = 5
evidence = ["evidence/**"]
"#
    );
    toml::from_str(&text).expect("a manifest this crate can read")
}

fn happy() -> Manifest {
    manifest(
        "echo start >> marks; touch up",
        "test -f up",
        "echo journey >> marks; mkdir -p evidence; printf 'a trace' > evidence/trace.txt",
        "echo stop >> marks; rm -f up",
        "",
    )
}

/// The cancellation flag belongs to the whole process: a test that sets it holds this for writing,
/// and every other test that runs a stack holds it for reading, so none runs while it is set.
static FLAG: std::sync::RwLock<()> = std::sync::RwLock::new(());

fn drive(
    manifest: &Manifest,
    place: &Place,
    lookup: impl Fn(&str) -> Option<String>,
    services: &[&str],
    deadline: Option<Instant>,
) -> Ran {
    let _flag = FLAG
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    drive_unlocked(manifest, place, lookup, services, deadline)
}

fn drive_unlocked(
    manifest: &Manifest,
    place: &Place,
    lookup: impl Fn(&str) -> Option<String>,
    services: &[&str],
    deadline: Option<Instant>,
) -> Ran {
    let services: Vec<String> = services.iter().map(|s| (*s).to_owned()).collect();
    let printed = Tail::new(50);
    let mut beat = || Go::On;
    stack::run(
        stack::Launch {
            manifest,
            stack: manifest.stack.as_ref().expect("a stack"),
            workspace: &place.0,
            lookup,
            services: &services,
            deadline,
            printed: &printed,
        },
        Tick {
            every: Duration::from_secs(1),
            call: &mut beat,
        },
    )
}

/// Whether a process whose command line holds `pattern` is running.
fn running(pattern: &str) -> bool {
    std::process::Command::new("pgrep")
        .args(["-f", pattern])
        .output()
        .is_ok_and(|output| output.status.success())
}

fn report(ran: &Ran) -> Value {
    serde_json::to_value(&ran.result).expect("JSON")["report"].clone()
}

fn outcome(ran: &Ran) -> String {
    serde_json::to_value(&ran.result).expect("JSON")["outcome"]
        .as_str()
        .expect("an outcome")
        .to_owned()
}

#[test]
fn a_stack_is_started_reached_driven_by_its_journey_and_stopped_and_the_evidence_is_kept() {
    let place = Place::new("happy");

    let ran = drive(&happy(), &place, |_| None, &[], None);

    assert_eq!(outcome(&ran), "passed", "{:?}", ran.failure);
    assert_eq!(place.marks(), "start\njourney\nstop\n");
    let report = report(&ran);
    assert_eq!(report["started"], true);
    assert_eq!(report["reached"], true);
    assert_eq!(report["journey"], "passed");
    assert_eq!(report["stopped"], true);
    let evidence = report["evidence"].as_array().expect("evidence");
    assert_eq!(evidence.len(), 1);
    assert_eq!(evidence[0]["path"], "evidence/trace.txt");
    assert_eq!(evidence[0]["bytes"], 7);
    assert_eq!(
        evidence[0]["sha256"],
        executor::stream::sha256_hex(b"a trace")
    );
    assert!(!place.0.join("up").exists(), "the stack was stopped");
}

#[test]
fn a_journey_that_fails_is_a_failure_and_the_stack_is_still_stopped_and_the_evidence_kept() {
    let place = Place::new("journey-fails");
    let manifest = manifest(
        "echo start >> marks; touch up",
        "test -f up",
        "mkdir -p evidence; echo seen > evidence/screenshot.txt; exit 1",
        "echo stop >> marks; rm -f up",
        "",
    );

    let ran = drive(&manifest, &place, |_| None, &[], None);

    assert_eq!(outcome(&ran), "failed");
    assert!(
        ran.failure
            .as_deref()
            .is_some_and(|f| f.contains("journey"))
    );
    assert!(place.marks().ends_with("stop\n"), "{}", place.marks());
    assert_eq!(report(&ran)["journey"], "failed");
    assert_eq!(
        report(&ran)["evidence"][0]["path"],
        "evidence/screenshot.txt",
        "what the journey left before it failed is the evidence of how"
    );
}

#[test]
fn a_stack_that_is_never_reached_fails_without_a_journey_and_is_stopped() {
    let place = Place::new("not-reached");
    let manifest = manifest(
        "echo start >> marks",
        "false",
        "echo journey >> marks",
        "echo stop >> marks",
        "",
    );

    let ran = drive(&manifest, &place, |_| None, &[], None);

    assert_eq!(outcome(&ran), "failed");
    assert!(
        ran.failure
            .as_deref()
            .is_some_and(|f| f.contains("not reached"))
    );
    assert_eq!(place.marks(), "start\nstop\n", "no journey, and a stop");
}

#[test]
fn a_stack_that_does_not_start_fails_and_the_stop_still_runs_to_clean_up_what_it_left() {
    let place = Place::new("no-start");
    let manifest = manifest(
        "echo start >> marks; exit 3",
        "true",
        "echo journey >> marks",
        "echo stop >> marks",
        "",
    );

    let ran = drive(&manifest, &place, |_| None, &[], None);

    assert_eq!(outcome(&ran), "failed");
    assert_eq!(place.marks(), "start\nstop\n");
}

#[test]
fn a_stack_that_cannot_be_stopped_is_a_failure_even_when_the_journey_passed() {
    let place = Place::new("no-stop");
    let manifest = manifest("touch up", "test -f up", "true", "exit 1", "");

    let ran = drive(&manifest, &place, |_| None, &[], None);

    assert_eq!(outcome(&ran), "failed");
    assert!(
        ran.failure
            .as_deref()
            .is_some_and(|f| f.contains("stopped"))
    );
    assert_eq!(report(&ran)["stopped"], false);
}

#[test]
fn a_journey_that_does_not_end_is_stopped_at_its_time_and_the_stack_is_stopped() {
    let place = Place::new("slow");
    let mut manifest = manifest(
        "touch up",
        "test -f up",
        "exec sleep 7394",
        "echo stop >> marks",
        "",
    );
    manifest
        .stack
        .as_mut()
        .expect("a stack")
        .journey
        .timeout_seconds = 1;

    let ran = drive(&manifest, &place, |_| None, &[], None);

    assert_eq!(outcome(&ran), "failed");
    assert_eq!(report(&ran)["journey"], "timed_out");
    assert!(
        !running("sleep 7394"),
        "the journey's process was left running"
    );
    assert_eq!(place.marks(), "stop\n");
}

#[test]
fn no_command_is_given_longer_than_the_run_has_left() {
    let place = Place::new("deadline");
    // The journey is allowed five seconds, and the run has one.
    let manifest = manifest(
        "touch up",
        "test -f up",
        "exec sleep 7395",
        "echo stop >> marks",
        "",
    );

    let ran = drive(
        &manifest,
        &place,
        |_| None,
        &[],
        Some(Instant::now() + Duration::from_secs(1)),
    );

    // Its own limit was five seconds, so a journey cut at one was cut by what the run had left.
    assert_eq!(report(&ran)["journey"], "timed_out");
    assert!(
        !running("sleep 7395"),
        "the journey's process was left running"
    );
    assert_eq!(place.marks(), "stop\n", "and it is still stopped");
}

#[test]
fn a_service_the_machine_does_not_provide_leaves_the_stack_unstarted_and_says_which() {
    let place = Place::new("service");
    let manifest = manifest(
        "echo start >> marks",
        "true",
        "true",
        "echo stop >> marks",
        "services = [\"postgres\", \"redis\"]",
    );

    let ran = drive(&manifest, &place, |_| None, &["redis"], None);

    assert_eq!(outcome(&ran), "skipped");
    assert!(
        ran.failure.is_none(),
        "a machine that cannot run it is not a failed change"
    );
    let said = serde_json::to_value(&ran.result).expect("JSON")["reason"].to_string();
    assert!(
        said.contains("postgres") && !said.contains("does not provide redis"),
        "{said}"
    );
    assert_eq!(place.marks(), "", "nothing was started or stopped");

    let provided = drive(
        &manifest,
        &Place::new("service-ok"),
        |_| None,
        &["postgres", "redis"],
        None,
    );
    assert_eq!(outcome(&provided), "passed");
}

#[test]
fn a_variable_that_is_not_set_leaves_the_stack_unstarted_and_a_secret_is_given_by_name_only() {
    let place = Place::new("secret");
    let extra = "[stack.requires]\nPREVIEW_TOKEN = \"secret\"";
    // The variable table must sit before [stack.journey], so it is part of `extra` above it.
    let manifest = manifest(
        "echo \"token=$PREVIEW_TOKEN\" >> marks",
        "true",
        "echo \"seen=$PREVIEW_TOKEN other=${SOMETHING_ELSE:-unset}\" >> marks",
        "true",
        extra,
    );

    let missing = drive(&manifest, &place, |_| None, &[], None);
    assert_eq!(outcome(&missing), "skipped");
    assert_eq!(place.marks(), "");

    let given = drive(
        &manifest,
        &place,
        |name| (name == "PREVIEW_TOKEN").then(|| "s3cret".to_owned()),
        &[],
        None,
    );
    assert_eq!(outcome(&given), "passed", "{:?}", given.failure);
    assert!(place.marks().contains("token=s3cret"), "{}", place.marks());
    assert!(place.marks().contains("other=unset"), "{}", place.marks());
    let said = serde_json::to_string(&given.result).expect("JSON");
    assert!(
        !said.contains("s3cret"),
        "the value is never in the result: {said}"
    );
}

#[test]
fn only_what_the_manifest_names_as_evidence_is_kept_and_not_what_is_outside_the_workspace() {
    let place = Place::new("evidence");
    let manifest = manifest(
        "touch up",
        "test -f up",
        "mkdir -p evidence other; echo a > evidence/a.txt; echo b > other/b.txt; echo c > ../outside.txt",
        "rm -f up",
        "",
    );

    let ran = drive(&manifest, &place, |_| None, &[], None);

    let paths: Vec<String> = report(&ran)["evidence"]
        .as_array()
        .expect("evidence")
        .iter()
        .map(|file| file["path"].as_str().expect("a path").to_owned())
        .collect();
    assert_eq!(paths, ["evidence/a.txt"]);
    let _ = std::fs::remove_file(place.0.join("../outside.txt"));
}

#[test]
fn a_link_in_the_evidence_is_not_followed_out_of_the_workspace() {
    let place = Place::new("evidence-link");
    let outside = place.0.with_extension("outside.txt");
    std::fs::write(&outside, "not the workspace's").expect("a file outside");
    let manifest = manifest(
        "touch up",
        "test -f up",
        &format!(
            "mkdir -p evidence; echo a > evidence/a.txt; ln -s {} evidence/link.txt",
            outside.display()
        ),
        "rm -f up",
        "",
    );

    let ran = drive(&manifest, &place, |_| None, &[], None);

    let paths: Vec<String> = report(&ran)["evidence"]
        .as_array()
        .expect("evidence")
        .iter()
        .map(|file| file["path"].as_str().expect("a path").to_owned())
        .collect();
    let _ = std::fs::remove_file(&outside);
    assert_eq!(
        paths,
        ["evidence/a.txt"],
        "a link to a file outside is not evidence"
    );
}

#[test]
fn no_more_than_the_most_files_are_kept_as_evidence_in_name_order() {
    let place = Place::new("evidence-count");
    let manifest = manifest(
        "touch up",
        "test -f up",
        // Made by a few processes, not two for each file, so the journey's own time does not
        // grow with how slowly the machine starts one.
        "mkdir -p evidence; seq -f 'evidence/f%04g.txt' 0 229 | xargs touch",
        "rm -f up",
        "",
    );

    let ran = drive(&manifest, &place, |_| None, &[], None);

    let report = report(&ran);
    let kept = report["evidence"].as_array().expect("evidence");
    assert_eq!(kept.len(), 200, "the most that are kept");
    assert_eq!(kept[0]["path"], "evidence/f0000.txt");
    assert_eq!(kept[199]["path"], "evidence/f0199.txt", "in name order");
}

#[test]
fn a_file_too_large_to_hash_is_kept_with_its_size_and_no_hash() {
    let place = Place::new("evidence-large");
    let manifest = manifest(
        "touch up",
        "test -f up",
        "mkdir -p evidence; echo small > evidence/small.txt; head -c 26214401 /dev/zero > evidence/large.bin",
        "rm -f up",
        "",
    );

    let ran = drive(&manifest, &place, |_| None, &[], None);

    let report = report(&ran);
    let kept = report["evidence"].as_array().expect("evidence");
    let named = |name: &str| {
        kept.iter()
            .find(|file| file["path"] == name)
            .unwrap_or_else(|| panic!("{name} is not kept: {report}"))
    };
    assert_eq!(named("evidence/large.bin")["bytes"], 26_214_401);
    assert_eq!(named("evidence/large.bin")["sha256"], "");
    assert_ne!(named("evidence/small.txt")["sha256"], "");
}

#[test]
fn the_toolchain_wrapper_is_put_in_front_of_each_command() {
    let place = Place::new("wrapper");
    let mut manifest = happy();
    manifest.toolchain = Some(
        toml::from_str(
            "wrapper = [\"sh\", \"-c\", \"echo wrapped >> marks; exec \\\"$@\\\"\", \"wrap\"]",
        )
        .expect("a toolchain"),
    );

    let ran = drive(&manifest, &place, |_| None, &[], None);

    assert_eq!(outcome(&ran), "passed", "{:?}", ran.failure);
    assert_eq!(
        place.marks().matches("wrapped").count(),
        4,
        "{}",
        place.marks()
    );
}

#[allow(dead_code)]
fn _uses(_: &Path) {}

#[test]
fn a_stack_is_stopped_even_when_the_run_was_cancelled_and_the_cancellation_still_stands() {
    let _flag = FLAG
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let place = Place::new("cancelled");
    heph::process::cancel();

    let ran = drive_unlocked(&happy(), &place, |_| None, &[], None);
    let still_cancelled = heph::process::cancelled();
    heph::process::reset_cancellation();

    assert!(
        place.marks().contains("stop"),
        "the stop command was not run: {:?}",
        place.marks()
    );
    assert_eq!(report(&ran)["stopped"], true);
    assert!(still_cancelled, "the cancellation was lost");
}

#[test]
fn a_timeout_too_large_to_add_to_the_clock_is_a_long_wait_and_not_a_panic() {
    let place = Place::new("huge-timeouts");
    let mut huge = happy();
    let stack = huge.stack.as_mut().expect("a stack");
    stack.timeout_seconds = u64::MAX;
    stack.ready_timeout_seconds = u64::MAX;
    stack.journey.timeout_seconds = u64::MAX;

    let ran = drive(&huge, &place, |_| None, &[], None);

    assert_eq!(outcome(&ran), "passed", "{:?}", ran.failure);
}

/// A port nothing is listening on, found by asking the system for one and giving it back.
fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .expect("a port")
        .local_addr()
        .expect("an address")
        .port()
}

#[test]
fn a_journey_through_a_stand_in_http_app_is_driven_over_the_network_and_the_app_is_gone_after() {
    let place = Place::new("http-app");
    std::fs::write(place.0.join("served.txt"), "what the app serves\n").expect("a file");
    let port = free_port();
    let url = format!("http://127.0.0.1:{port}");
    let manifest = manifest(
        // The app leaves the start command's process group, as a container daemon's does: what
        // stays in the group is stopped when the command ends.
        &format!(
            "python3 -c 'import subprocess, sys; p = subprocess.Popen([\"python3\", \"-m\", \"http.server\", sys.argv[1], \"--bind\", \"127.0.0.1\"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True); open(\"app.pid\", \"w\").write(str(p.pid))' {port}"
        ),
        &format!("curl -sf {url}/served.txt >/dev/null"),
        &format!("mkdir -p evidence; curl -sf {url}/served.txt > evidence/page.txt"),
        "kill $(cat app.pid)",
        "",
    );

    let ran = drive(&manifest, &place, |_| None, &[], None);

    assert_eq!(outcome(&ran), "passed", "{:?}", ran.failure);
    let report = report(&ran);
    assert_eq!(report["reached"], true);
    let evidence = report["evidence"].as_array().expect("evidence");
    assert_eq!(evidence.len(), 1, "{report}");
    assert_eq!(evidence[0]["path"], "evidence/page.txt");
    assert_eq!(
        evidence[0]["sha256"],
        executor::stream::sha256_hex(b"what the app serves\n"),
        "the evidence is what the app served over the network"
    );
    // After the stop the app no longer answers: nothing is left running.
    let mut gone = false;
    for _ in 0..50 {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
            gone = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(
        gone,
        "the app still answers on {port} after the stack was stopped"
    );
}

#[test]
fn an_evidence_pattern_that_is_not_a_pattern_fails_the_gate_and_does_not_pass_with_no_evidence() {
    let place = Place::new("bad-glob");
    let mut manifest = happy();
    manifest.stack.as_mut().expect("a stack").journey.evidence = vec!["evidence/[".to_owned()];

    let ran = drive(&manifest, &place, |_| None, &[], None);

    assert_eq!(outcome(&ran), "failed", "{:?}", ran.failure);
    assert!(
        ran.failure
            .as_deref()
            .is_some_and(|reason| reason.contains("evidence/[")),
        "{:?}",
        ran.failure
    );
    assert_eq!(
        place.marks(),
        "start\njourney\nstop\n",
        "and it is still stopped"
    );
}

#[test]
fn a_single_star_in_an_evidence_pattern_does_not_reach_into_a_folder() {
    let place = Place::new("evidence-star");
    let mut manifest = manifest(
        "touch up",
        "test -f up",
        "mkdir -p evidence/deep; echo a > evidence/a.txt; echo b > evidence/deep/b.txt",
        "rm -f up",
        "",
    );
    manifest.stack.as_mut().expect("a stack").journey.evidence = vec!["evidence/*".to_owned()];

    let ran = drive(&manifest, &place, |_| None, &[], None);

    let paths: Vec<String> = report(&ran)["evidence"]
        .as_array()
        .expect("evidence")
        .iter()
        .map(|file| file["path"].as_str().expect("a path").to_owned())
        .collect();
    assert_eq!(paths, ["evidence/a.txt"]);
}
