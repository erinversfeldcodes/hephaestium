//! A repository names its own worker image in its manifest, and a run for it happens in that
//! image, under the limits every contained run has. A repository with none runs in the worker's
//! own image and the run says so. An image that is not built on the base worker image of this
//! release is refused before anything runs in it, and the run ends blocked.
//!
//! The container is a stand-in `docker`: it logs each call, answers `image inspect` with the label
//! the test gave the image, and runs what it is given after the image where it stands. No real
//! image or daemon is used here.

mod common;

use std::fmt::Write as _;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use common::rig as a_rig;
use common::{Scratch, agent_script, manifest, run_extra};
use contracts::v1alpha1::finished::Outcome;
use executor::worker_image::{accepts, choose_with};

const BASE_LABEL: &str = "dev.hephaestium.worker-base";
const OWN: &str = "ghcr.io/acme/app-worker:3";
const DEFAULT: &str = "test-image";

/// A `docker` that logs each call. `image inspect` prints the content of `labels/<image with / and
/// : made _>` when there is one, and nothing when there is not. `run` runs what follows the image.
fn stand_in_docker(scratch: &Scratch, labels: &[(&str, &str)]) -> (PathBuf, PathBuf) {
    let bin = scratch.path("bin");
    std::fs::create_dir_all(&bin).expect("a directory");
    for (image, label) in labels {
        scratch.write(&format!("labels/{}", file_of(image)), label);
    }
    let calls = scratch.path("docker-calls.log");
    let script = format!(
        r#"#!/bin/sh
printf '%s\037' "$@" >> {calls}
printf '\n' >> {calls}
if [ "$1" = image ]; then
  for last; do :; done
  f={labels}/$(printf '%s' "$last" | tr '/:' '__')
  [ -f "$f" ] && cat "$f"
  exit 0
fi
[ "$1" = run ] || exit 0
shift
dir=.
while [ $# -gt 0 ]; do
  case "$1" in
    --workdir) dir="$2"; shift 2;;
    {default}) shift; break;;
    {own}) shift; break;;
    --*=*|--rm|--init|--interactive|-i) shift;;
    -e) shift 2;;
    --*) shift 2;;
    *) shift;;
  esac
done
cd "$dir" && exec "$@"
"#,
        calls = calls.display(),
        labels = scratch.path("labels").display(),
        default = DEFAULT,
        own = OWN,
    );
    let docker = bin.join("docker");
    std::fs::write(&docker, script).expect("a script");
    std::fs::set_permissions(&docker, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    (bin, calls)
}

fn file_of(image: &str) -> String {
    image.replace(['/', ':'], "_")
}

fn calls_of(calls: &Path) -> Vec<Vec<String>> {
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

fn container_runs(calls: &Path) -> Vec<Vec<String>> {
    calls_of(calls)
        .into_iter()
        .filter(|call| call.first().is_some_and(|word| word == "run"))
        // The one question put to the image about its tools has no mount and no home, and is not
        // one of the run's commands.
        .filter(|call| !call.join(" ").contains("heph-tools-probe"))
        .collect()
}

fn a_manifest_naming(image: Option<&str>) -> String {
    let mut text = manifest(&[(&["sh", "-c", "touch bootstrap-ran"], None, 30)]);
    if let Some(image) = image {
        let _ = write!(text, "\n[worker]\nimage = \"{image}\"\n");
    }
    text
}

const FLAGS: [&str; 6] = [
    "--container",
    DEFAULT,
    "--container-network",
    "heph-run",
    "--container-proxy",
    "http://allowlist:3128",
];

fn path_with(bin: &Path) -> String {
    format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").expect("a PATH")
    )
}

/// A label of this build's own line: a development build is 0.0.0-dev.
const THIS_LINE: &str = "0.0.7";

#[test]
fn a_run_for_a_repository_that_names_an_image_runs_in_it_and_says_why() {
    let rig = a_rig("repo-image", &a_manifest_naming(Some(OWN)));
    let (bin, calls) = stand_in_docker(&rig.scratch, &[(OWN, THIS_LINE)]);

    let ran = run_extra(
        rig,
        &agent_script(""),
        false,
        &FLAGS,
        &[("PATH", &path_with(&bin))],
    );

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    let (outcome, reason) = common::finished(&ran.events());
    assert_eq!(outcome, Outcome::Completed, "{reason}");
    let runs = container_runs(&calls);
    assert_eq!(runs.len(), 2, "the setup step and the agent: {runs:?}");
    for call in &runs {
        assert!(call.iter().any(|word| word == OWN), "{call:?}");
        assert!(!call.iter().any(|word| word == DEFAULT), "{call:?}");
    }
    let log = ran.stderr();
    assert!(
        log.contains(OWN) && log.contains("manifest") && log.contains(DEFAULT),
        "the log says which image and why: {log}"
    );
    let chosen = ran.record().worker_image.expect("the record names it");
    assert_eq!(chosen.image, OWN);
    assert_eq!(chosen.source, "manifest");
    assert_eq!(chosen.base_version, THIS_LINE);
    // What a person who drops into the run later starts is the repository's image.
    let kept = std::fs::read_to_string(ran.scratch.path("container.json")).expect("kept");
    assert!(kept.contains(OWN) && !kept.contains(DEFAULT), "{kept}");
}

#[test]
fn a_repository_that_names_no_image_runs_in_the_workers_own_and_says_so() {
    let rig = a_rig("repo-no-image", &a_manifest_naming(None));
    let (bin, calls) = stand_in_docker(&rig.scratch, &[(DEFAULT, THIS_LINE)]);

    let ran = run_extra(
        rig,
        &agent_script(""),
        false,
        &FLAGS,
        &[("PATH", &path_with(&bin))],
    );

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    let runs = container_runs(&calls);
    assert_eq!(runs.len(), 2, "{runs:?}");
    assert!(
        runs.iter()
            .all(|call| call.iter().any(|word| word == DEFAULT)),
        "{runs:?}"
    );
    let log = ran.stderr();
    assert!(
        log.contains("names no worker image") && log.contains(DEFAULT),
        "the log says it fell back, and to what: {log}"
    );
    let chosen = ran.record().worker_image.expect("the record names it");
    assert_eq!(
        (chosen.image.as_str(), chosen.source.as_str()),
        (DEFAULT, "worker")
    );
}

#[test]
fn the_workers_own_image_without_the_label_is_only_warned_about() {
    let rig = a_rig("repo-default-unlabelled", &a_manifest_naming(None));
    let (bin, _) = stand_in_docker(&rig.scratch, &[]);

    let ran = run_extra(
        rig,
        &agent_script(""),
        false,
        &FLAGS,
        &[("PATH", &path_with(&bin))],
    );

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    let (outcome, reason) = common::finished(&ran.events());
    assert_eq!(outcome, Outcome::Completed, "{reason}");
    assert!(
        ran.stderr().contains("warning") && ran.stderr().contains(BASE_LABEL),
        "{}",
        ran.stderr()
    );
}

fn blocked_for(labels: &[(&str, &str)], name: &str) -> (common::Ran, Vec<Vec<String>>) {
    let rig = a_rig(name, &a_manifest_naming(Some(OWN)));
    let (bin, calls) = stand_in_docker(&rig.scratch, labels);
    let ran = run_extra(
        rig,
        &agent_script(""),
        false,
        &FLAGS,
        &[("PATH", &path_with(&bin))],
    );
    let runs = container_runs(&calls);
    (ran, runs)
}

#[test]
fn an_image_without_the_label_is_refused_and_the_run_ends_blocked_with_a_message_that_names_it() {
    let (ran, runs) = blocked_for(&[], "repo-unlabelled");

    let (outcome, reason) = common::finished(&ran.events());
    assert_eq!(outcome, Outcome::Blocked, "{reason}");
    for needed in [OWN, BASE_LABEL, "0.0.x"] {
        assert!(reason.contains(needed), "{needed} is not in: {reason}");
    }
    assert!(
        ran.record().question.contains(OWN),
        "a person is asked: {:?}",
        ran.record().question
    );
    assert!(runs.is_empty(), "nothing ran in the image: {runs:?}");
}

#[test]
fn an_image_whose_base_is_of_another_version_is_refused_and_the_message_names_both() {
    let (ran, runs) = blocked_for(&[(OWN, "0.9.4")], "repo-old-base");

    let (outcome, reason) = common::finished(&ran.events());
    assert_eq!(outcome, Outcome::Blocked, "{reason}");
    for needed in [OWN, BASE_LABEL, "0.9.4", "0.0.x"] {
        assert!(reason.contains(needed), "{needed} is not in: {reason}");
    }
    assert!(runs.is_empty(), "nothing ran in the image: {runs:?}");
}

#[test]
fn the_rule_accepts_the_same_major_and_minor_and_nothing_else() {
    assert_eq!(accepts("0.140.2", "0.140.0"), Ok(()));
    assert_eq!(accepts("0.140.2", "0.140.9"), Ok(()));
    assert_eq!(accepts("0.140.2-rc.1", "0.140.2"), Ok(()));
    for label in ["0.139.9", "0.141.0", "1.140.0", "latest", ""] {
        assert!(accepts("0.140.2", label).is_err(), "{label:?} was accepted");
    }
}

#[test]
fn an_image_that_cannot_be_read_is_refused_for_a_manifest_and_warned_about_for_the_worker() {
    let unreadable = |_: &str| Err("no such image".to_owned());
    let refused = choose_with(Some(OWN), DEFAULT, "0.1.0", unreadable).expect_err("refused");
    assert!(
        refused.contains(OWN) && refused.contains("no such image"),
        "{refused}"
    );
    let warned = choose_with(None, DEFAULT, "0.1.0", unreadable).expect("only warned");
    assert_eq!(warned.image, DEFAULT);
    assert!(warned.why.contains("warning"), "{}", warned.why);
}

#[test]
fn a_repositorys_image_runs_under_the_same_limits_as_the_base() {
    let rig = a_rig("repo-image-limits", &a_manifest_naming(Some(OWN)));
    let (bin, calls) = stand_in_docker(&rig.scratch, &[(OWN, THIS_LINE)]);

    let ran = run_extra(
        rig,
        &agent_script(""),
        false,
        &FLAGS,
        &[("PATH", &path_with(&bin))],
    );

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    let runs = container_runs(&calls);
    assert_eq!(runs.len(), 2, "{runs:?}");
    for call in &runs {
        assert!(call.iter().any(|word| word == OWN), "{call:?}");
        heph::container::holds_limits(call, false).unwrap_or_else(|why| panic!("{why}: {call:?}"));
        let line = call.join(" ");
        assert!(line.contains("--tmpfs /tmp:exec,size=1g"), "{line}");
        assert!(line.contains("--network heph-run"), "{line}");
        assert!(line.contains("HTTPS_PROXY=http://allowlist:3128"), "{line}");
        for widened in ["--privileged", "--network=host", "--pid=host", "--cap-add"] {
            assert!(
                !call.iter().any(|word| word == widened),
                "{widened}: {line}"
            );
        }
    }
}

#[test]
fn a_limit_that_is_missing_from_a_repositorys_run_is_found_by_the_check() {
    // The planted violation: the line a repository's image would get if the limits were not
    // applied to it, each limit taken out in turn.
    let full: Vec<String> = [
        "docker",
        "run",
        "--rm",
        "--user",
        "1:1",
        "--cap-drop",
        "ALL",
        "--security-opt",
        "no-new-privileges",
        "--network",
        "heph-run",
        "-e",
        "NO_PROXY=localhost,127.0.0.1",
        OWN,
    ]
    .map(str::to_owned)
    .to_vec();
    assert_eq!(heph::container::holds_limits(&full, false), Ok(()));
    let without = |drop: &[&str]| -> Vec<String> {
        let mut words = full.clone();
        for word in drop {
            let at = words.iter().position(|w| w == word).expect("a word");
            words.remove(at);
        }
        words
    };
    assert!(heph::container::holds_limits(&without(&["--cap-drop", "ALL"]), false).is_err());
    assert!(heph::container::holds_limits(&without(&["--network", "heph-run"]), false).is_err());
}

#[test]
fn a_manifest_cannot_name_an_image_that_turns_a_limit_off() {
    // One word of a reference, with a flag in it, is not a reference the manifest accepts, and
    // nothing is started for it.
    let rig = a_rig(
        "repo-image-flag",
        &a_manifest_naming(Some("ghcr.io/acme/app:1 --privileged")),
    );
    let (bin, calls) = stand_in_docker(&rig.scratch, &[]);

    let ran = run_extra(
        rig,
        &agent_script(""),
        false,
        &FLAGS,
        &[("PATH", &path_with(&bin))],
    );

    let (outcome, reason) = common::finished(&ran.events());
    assert_ne!(outcome, Outcome::Completed, "{reason}");
    assert_eq!(container_runs(&calls).len(), 0);
}

#[test]
fn the_question_about_the_images_tools_is_put_once_to_the_chosen_image_under_the_limits() {
    let rig = a_rig("repo-image-tools", &a_manifest_naming(Some(OWN)));
    let (bin, calls) = stand_in_docker(&rig.scratch, &[(OWN, THIS_LINE)]);

    let ran = run_extra(
        rig,
        &agent_script(""),
        false,
        &FLAGS,
        &[("PATH", &path_with(&bin))],
    );

    assert_eq!(ran.code(), 0, "{}", ran.stderr());
    let asked: Vec<Vec<String>> = calls_of(&calls)
        .into_iter()
        .filter(|call| call.join(" ").contains("heph-tools-probe"))
        .collect();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(asked[0].iter().any(|word| word == OWN), "{asked:?}");
    heph::container::holds_limits(&asked[0], false)
        .unwrap_or_else(|why| panic!("{why}: {:?}", asked[0]));
}
