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

/// Publish and then fill, counting the heartbeats each sent. A tick of no length is always
/// due, so every chance to send one is counted.
fn beats(home: &Path, shared: &Path, go: Go) -> (usize, Result<(), String>) {
    let mut count = 0;
    let mut call = || {
        count += 1;
        go
    };
    let mut tick = Tick {
        every: Duration::ZERO,
        call: &mut call,
    };
    let ended = caches::publish(home, shared, 10_000_000, Duration::from_secs(5), &mut tick);
    (count, ended)
}

#[test]
fn a_long_copy_keeps_sending_heartbeats_and_stops_when_told_to() {
    let (home, shared) = scratch("beats");
    for n in 0..5 {
        file(&home, &format!(".hex/packages/hexpm/{n}.tar"), 10, 0);
    }
    let (sent, ended) = beats(&home, &shared, Go::On);
    ended.expect("published");
    assert!(sent >= 5, "one chance for each file: {sent}");

    let (other, _) = scratch("beats-filled");
    let mut counted = 0;
    {
        let mut counting = || {
            counted += 1;
            Go::On
        };
        let mut tick = Tick {
            every: Duration::ZERO,
            call: &mut counting,
        };
        caches::fill(&shared, &other, Duration::from_secs(5), &mut tick).expect("filled");
    }
    assert!(counted >= 5, "{counted}");

    let (again, _) = scratch("beats-stopped");
    let (sent, ended) = beats(&home, &again.with_extension("shared"), Go::Stop);
    assert_eq!(sent, 1, "it stops at the first");
    assert!(ended.expect_err("stopped").contains("stopped"));
}

#[test]
fn one_large_file_sends_heartbeats_while_it_is_copied() {
    let (home, shared) = scratch("beats-one-file");
    let source = home.join(".hex/packages/hexpm/big.tar");
    std::fs::create_dir_all(source.parent().expect("a parent")).expect("a directory");
    std::fs::write(&source, vec![7_u8; 6 << 20]).expect("a large file");

    let (sent, ended) = beats(&home, &shared, Go::On);

    ended.expect("published");
    assert!(sent >= 6, "one for each megabyte of the one file: {sent}");
}

#[test]
fn a_stop_in_the_middle_of_one_large_file_leaves_nothing_of_it_published() {
    let (home, shared) = scratch("beats-stop-mid-file");
    let source = home.join(".hex/packages/hexpm/big.tar");
    std::fs::create_dir_all(source.parent().expect("a parent")).expect("a directory");
    std::fs::write(&source, vec![7_u8; 6 << 20]).expect("a large file");

    let (sent, ended) = beats(&home, &shared, Go::Stop);

    assert!(ended.is_err());
    assert!(sent <= 2, "it stopped at once: {sent}");
    assert!(!shared.join(".hex/packages/hexpm/big.tar").exists());
    assert!(
        !shared
            .join(".hex/packages/hexpm/big.tar.publishing")
            .exists()
    );
}

#[test]
fn a_read_only_file_is_published_and_nothing_is_left_beside_it() {
    use std::os::unix::fs::PermissionsExt as _;
    let (home, shared) = scratch("read-only");
    let source = file(&home, ".hex/packages/hexpm/sealed.tar", 10, 5);
    std::fs::set_permissions(&source, std::fs::Permissions::from_mode(0o444)).expect("chmod");

    publish(&home, &shared, 10_000);

    let published = shared.join(".hex/packages/hexpm");
    let names: Vec<String> = std::fs::read_dir(&published)
        .expect("a directory")
        .map(|entry| {
            entry
                .expect("an entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert_eq!(names, ["sealed.tar"]);
}

#[test]
fn a_file_whose_content_changed_is_published_again() {
    let (home, shared) = scratch("changed");
    let source = file(&home, ".hex/packages/hexpm/same-name.tar", 10, 5);
    publish(&home, &shared, 10_000);
    std::fs::write(&source, vec![9_u8; 20_000]).expect("changed");

    publish(&home, &shared, 10_000);

    let published = std::fs::read(shared.join(".hex/packages/hexpm/same-name.tar")).expect("read");
    assert_eq!(published, vec![9_u8; 20_000]);
}
