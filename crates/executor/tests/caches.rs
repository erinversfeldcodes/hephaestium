//! Hex and npm keep what they fetch in caches shared by the runs of a machine. A run works on
//! a copy of its own: it is filled from the shared caches before the bootstrap steps, and what
//! those steps added is published after they succeeded. Nothing the agent does reaches them.

mod common;

use std::path::{Path, PathBuf};

use common::{Ran, Scratch, finished, manifest, run_with_env, source, workload};
use contracts::v1alpha1::event::Kind;
use contracts::v1alpha1::finished::Outcome;
use serde_json::json;

/// A run whose bootstrap step is `bootstrap` and whose agent is `agent`, with the shared
/// caches in `shared`.
fn run(
    name: &str,
    shared: &Path,
    bootstrap: &str,
    agent: &str,
    environment: &[(&str, &str)],
) -> Ran {
    let scratch = Scratch::new(name);
    let steps: [(&[&str], Option<&str>, u64); 1] = [(&["sh", "-c", bootstrap], None, 60)];
    let (_, commit) = source(&scratch, &manifest(&steps));
    let shared = shared.display().to_string();
    let mut all = vec![("HEPH_CACHE_DIR", shared.as_str())];
    all.extend_from_slice(environment);
    run_with_env(
        scratch,
        &workload(&commit),
        None,
        &[
            "--agent-command",
            &json!(["sh", "-c", agent]).to_string(),
            "--heartbeat-seconds",
            "1",
        ],
        &all,
    )
}

fn shared(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("heph-caches-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    path
}

/// A bootstrap that fetches a package into each cache unless it is there already, and says
/// which it fetched in `../fetched`.
const FETCH: &str = "for d in .hex/packages .mix/archives .npm/_cacache; do mkdir -p $HOME/$d; \
    if [ ! -f $HOME/$d/pkg ]; then echo contents > $HOME/$d/pkg; echo $d >> ../fetched; fi; done; touch ../fetched";

fn fetched(ran: &Ran) -> String {
    std::fs::read_to_string(ran.scratch.path("work/fetched")).expect("what was fetched")
}

#[test]
fn a_second_run_fetches_nothing_it_already_has() {
    let shared = shared("second");

    let first = run("caches-first", &shared, FETCH, "true", &[]);
    assert_eq!(
        finished(&first.events()).0,
        Outcome::Completed,
        "{}",
        first.stderr()
    );
    assert_eq!(fetched(&first).lines().count(), 3);

    let second = run("caches-second", &shared, FETCH, "true", &[]);
    assert_eq!(fetched(&second), "", "{}", second.stderr());
}

#[test]
fn what_the_agent_writes_never_reaches_the_shared_caches() {
    let shared = shared("agent");

    let ran = run(
        "caches-agent",
        &shared,
        FETCH,
        "echo poisoned > $HOME/.hex/packages/pkg; echo extra > $HOME/.npm/_cacache/extra",
        &[],
    );

    assert_eq!(
        finished(&ran.events()).0,
        Outcome::Completed,
        "{}",
        ran.stderr()
    );
    assert_eq!(
        std::fs::read_to_string(shared.join(".hex/packages/pkg")).expect("shared"),
        "contents\n"
    );
    assert!(!shared.join(".npm/_cacache/extra").exists());
}

#[test]
fn a_bootstrap_that_failed_publishes_nothing() {
    let shared = shared("failed");

    run(
        "caches-failed",
        &shared,
        "mkdir -p $HOME/.hex; echo half > $HOME/.hex/partial; exit 1",
        "true",
        &[],
    );

    assert!(!shared.join(".hex/partial").exists());
}

#[test]
fn a_run_that_cannot_have_the_caches_waits_a_bounded_time_beating_then_goes_on_without() {
    let shared = shared("held");
    std::fs::create_dir_all(&shared).expect("a directory");
    let lock = std::fs::File::create(shared.join("lock")).expect("a lock file");
    rustix::fs::flock(&lock, rustix::fs::FlockOperation::LockExclusive).expect("held");

    let ran = run(
        "caches-held",
        &shared,
        FETCH,
        "true",
        &[("HEPH_CACHE_WAIT_SECONDS", "3")],
    );

    assert_eq!(
        finished(&ran.events()).0,
        Outcome::Completed,
        "{}",
        ran.stderr()
    );
    assert!(
        ran.stderr().contains("without the shared caches"),
        "{}",
        ran.stderr()
    );
    assert!(
        ran.events()
            .iter()
            .any(|event| matches!(event.kind, Some(Kind::Heartbeat(_)))),
        "it beat while it waited"
    );
    assert_eq!(fetched(&ran).lines().count(), 3, "it fetched for itself");
}

#[test]
fn runs_at_the_same_time_each_complete_and_leave_whole_files() {
    let shared = shared("together");
    // Each writes the same large file slowly enough that the two overlap.
    let slow = "mkdir -p $HOME/.hex; i=0; : > $HOME/.hex/big; while [ $i -lt 20 ]; do head -c 100000 /dev/zero >> $HOME/.hex/big; i=$((i+1)); sleep 0.05; done";
    let runs: Vec<Ran> = std::thread::scope(|scope| {
        ["a", "b", "c"]
            .map(|name| {
                let shared = &shared;
                scope.spawn(move || {
                    run(
                        &format!("caches-together-{name}"),
                        shared,
                        slow,
                        "true",
                        &[],
                    )
                })
            })
            .map(|handle| handle.join().expect("a run"))
            .into_iter()
            .collect()
    });

    for ran in &runs {
        assert_eq!(
            finished(&ran.events()).0,
            Outcome::Completed,
            "{}",
            ran.stderr()
        );
    }
    assert_eq!(
        std::fs::metadata(shared.join(".hex/big"))
            .expect("published")
            .len(),
        2_000_000
    );
}

// Two runs in turn: had the first shared anything, the second would not fetch it again.
#[test]
fn a_run_with_no_shared_caches_named_keeps_to_itself() {
    let run_once = |name: &str| {
        let scratch = Scratch::new(name);
        let steps: [(&[&str], Option<&str>, u64); 1] = [(&["sh", "-c", FETCH], None, 60)];
        let (_, commit) = source(&scratch, &manifest(&steps));
        let ran = run_with_env(
            scratch,
            &workload(&commit),
            None,
            &["--agent-command", &json!(["sh", "-c", "true"]).to_string()],
            &[],
        );
        assert_eq!(
            finished(&ran.events()).0,
            Outcome::Completed,
            "{}",
            ran.stderr()
        );
        fetched(&ran)
    };

    let all = ".hex/packages\n.mix/archives\n.npm/_cacache\n";
    assert_eq!(run_once("caches-none-first"), all);
    assert_eq!(run_once("caches-none-second"), all);
}

// A mistake in a setting is said, not read as if nothing had been set.
#[test]
fn a_cache_setting_that_is_not_a_whole_number_is_refused_by_name() {
    for (name, value) in [
        ("HEPH_CACHE_LIMIT_GB", "5GB"),
        ("HEPH_CACHE_WAIT_SECONDS", "-1"),
    ] {
        let at = shared(&format!("bad-{}", name.to_lowercase()));
        let ran = run(
            &format!("caches-bad-{}", name.to_lowercase()),
            &at,
            FETCH,
            "true",
            &[(name, value)],
        );

        let (outcome, reason) = finished(&ran.events());
        assert_eq!(outcome, Outcome::Failed, "{name}: {}", ran.stderr());
        assert!(reason.contains(name) && reason.contains(value), "{reason}");
    }
}
