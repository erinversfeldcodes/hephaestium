//! The shared package caches are held to a size: what was added longest ago goes first, and
//! only what a tool downloads again by itself is ever removed.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use heph::caches;
use heph::process::{Go, Tick};

fn scratch(name: &str) -> (PathBuf, PathBuf) {
    let root = std::env::temp_dir().join(format!("heph-cache-limit-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    (root.join("home"), root.join("shared"))
}

/// A file of `kilobytes` under `base`, added `days` ago.
fn file(base: &Path, path: &str, kilobytes: usize, days: u64) -> PathBuf {
    let full = base.join(path);
    std::fs::create_dir_all(full.parent().expect("a parent")).expect("directories");
    std::fs::write(&full, vec![7_u8; kilobytes * 1000]).expect("a file");
    let then = SystemTime::now() - Duration::from_secs(days * 86_400);
    std::fs::File::options()
        .write(true)
        .open(&full)
        .and_then(|f| f.set_modified(then))
        .expect("its time");
    full
}

fn publish(home: &Path, shared: &Path, limit_kilobytes: u64) {
    let mut call = || Go::On;
    let mut tick = Tick {
        every: Duration::from_secs(1),
        call: &mut call,
    };
    caches::publish(
        home,
        shared,
        limit_kilobytes * 1000,
        Duration::from_secs(5),
        &mut tick,
    )
    .expect("published");
}

#[test]
fn over_the_limit_the_packages_added_longest_ago_go_first() {
    let (home, shared) = scratch("oldest");
    let old = file(&shared, ".hex/packages/hexpm/old.tar", 400, 30);
    let older_npm = file(&shared, ".npm/_cacache/content-v2/sha512/aa/older", 400, 60);
    let recent = file(&shared, ".hex/packages/hexpm/recent.tar", 400, 1);
    file(&home, ".hex/packages/hexpm/new.tar", 400, 0);

    publish(&home, &shared, 1000);

    assert!(!older_npm.exists(), "added longest ago");
    assert!(!old.exists(), "added next longest ago");
    assert!(recent.exists());
    assert!(shared.join(".hex/packages/hexpm/new.tar").exists());
}

#[test]
fn what_a_tool_would_not_fetch_again_by_itself_is_never_removed() {
    let (home, shared) = scratch("kept");
    let archive = file(&shared, ".mix/archives/hex-2.0/ebin/hex.beam", 400, 90);
    let index = file(&shared, ".npm/_cacache/index-v5/aa/bb", 400, 90);
    let package = file(&shared, ".hex/packages/hexpm/one.tar", 400, 1);
    std::fs::create_dir_all(&home).expect("a home");

    publish(&home, &shared, 100);

    assert!(archive.exists());
    assert!(index.exists());
    assert!(!package.exists());
}

#[test]
fn under_the_limit_nothing_is_removed_and_npms_logs_are_never_shared() {
    let (home, shared) = scratch("under");
    let old = file(&shared, ".hex/packages/hexpm/old.tar", 400, 300);
    file(&home, ".npm/_logs/debug.log", 10, 0);

    publish(&home, &shared, 10_000);

    assert!(old.exists());
    assert!(!shared.join(".npm/_logs").exists());
}
