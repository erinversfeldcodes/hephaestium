//! The package caches that the runs of a machine share, so that what one fetched the next does
//! not fetch again.
//!
//! No tool ever works in the shared caches. A run works in caches of its own, which are filled
//! from the shared ones before its bootstrap steps and publish what those steps added after
//! they succeeded. So every step of a run, whatever it does to a cache, is safe beside other
//! runs, and nothing the agent writes afterwards reaches another run.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use rustix::fs::{FlockOperation, flock};
use rustix::io::Errno;

use crate::process::{Go, Tick};

/// The variable that names the shared caches. Without it a run keeps to its own.
pub const DIRECTORY_VARIABLE: &str = "HEPH_CACHE_DIR";

/// The variable that sets how many seconds a run waits for the shared caches.
pub const WAIT_VARIABLE: &str = "HEPH_CACHE_WAIT_SECONDS";

/// How long a run waits for another to finish with the shared caches before it goes on without
/// them. They are held only while files are copied, which is seconds for caches of some
/// hundreds of megabytes, so two minutes is a holder that is stuck.
pub const DEFAULT_WAIT: Duration = Duration::from_secs(120);

/// The variable that sets how many gigabytes (10^9 bytes) the shared caches may hold.
pub const LIMIT_VARIABLE: &str = "HEPH_CACHE_LIMIT_GB";

/// How much the shared caches may hold when nothing says. One setup of a repository with an
/// Elixir and a web part filled about 40 MB on 2026-11-30, so this is room for many
/// repositories and versions, and a twenty-fifth of the disk the machine then had free.
pub const DEFAULT_LIMIT: u64 = 5_000_000_000;

/// The parts of the caches that may be removed to keep to the limit: downloaded packages,
/// which a tool fetches again when it finds one gone. The tools' own installed programs and
/// their indexes are left, since half of one of those breaks a run instead of slowing it.
const REMOVABLE: [&str; 3] = [".hex/packages", ".npm/_cacache/content-v2", ".cache/rebar3"];

/// What is never shared: npm's logs of each run.
const NOT_SHARED: &str = ".npm/_logs";

/// How often a run that is waiting looks again.
const LOOK: Duration = Duration::from_millis(100);

/// The directories under a tool's home that are caches: Hex's, Mix's archives, npm's and
/// Rebar's.
const CACHES: [&str; 4] = [".hex", ".mix", ".npm", ".cache/rebar3"];

/// Where the shared caches are kept: beside the directory the runs are kept in. Never a cache
/// of the person's own.
#[must_use]
pub fn beside(runs: &Path) -> PathBuf {
    runs.parent().unwrap_or(runs).join("caches")
}

/// Fill the caches under `home` from the shared ones.
///
/// # Errors
///
/// Returns why the run goes on without them.
pub fn fill(shared: &Path, home: &Path, wait: Duration, tick: &mut Tick<'_>) -> Result<(), String> {
    // Many may read at once.
    let _held = hold(shared, FlockOperation::NonBlockingLockShared, wait, tick)?;
    let mut beat = Beat::new(tick);
    for cache in CACHES {
        let from = shared.join(cache);
        if from.is_dir() {
            copy(&from, &home.join(cache), false, &mut beat)
                .map_err(|e| format!("could not copy {}: {e}", from.display()))?;
        }
    }
    Ok(())
}

/// Publish what the caches under `home` hold that the shared ones lack or hold differently,
/// and then keep the shared ones to `limit` bytes. Each file appears whole or not at all.
///
/// # Errors
///
/// Returns why nothing, or not everything, was published.
pub fn publish(
    home: &Path,
    shared: &Path,
    limit: u64,
    wait: Duration,
    tick: &mut Tick<'_>,
) -> Result<(), String> {
    let _held = hold(shared, FlockOperation::NonBlockingLockExclusive, wait, tick)?;
    let mut beat = Beat::new(tick);
    for cache in CACHES {
        let from = home.join(cache);
        if from.is_dir() {
            copy(&from, &shared.join(cache), true, &mut beat)
                .map_err(|e| format!("could not publish {}: {e}", from.display()))?;
        }
    }
    keep_to(shared, limit, &mut beat)
        .map_err(|e| format!("could not keep the caches to their size: {e}"))
}

/// Remove downloaded packages, those added longest ago first, until the shared caches hold no
/// more than `limit` bytes or none is left to remove. When a file was added is its time, which
/// publishing sets. When it was last used cannot be told: filling a run's caches reads them
/// all.
fn keep_to(shared: &Path, limit: u64, beat: &mut Beat<'_, '_>) -> io::Result<()> {
    let mut held = 0_u64;
    let mut removable: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
    let mut directories = vec![shared.to_owned()];
    while let Some(directory) = directories.pop() {
        for entry in fs::read_dir(&directory)? {
            beat.send()?;
            let entry = entry?;
            let path = entry.path();
            let metadata = fs::symlink_metadata(&path)?;
            if metadata.is_dir() {
                directories.push(path);
                continue;
            }
            held = held.saturating_add(metadata.len());
            let may_go = REMOVABLE
                .iter()
                .any(|part| path.starts_with(shared.join(part)));
            if may_go && metadata.is_file() {
                removable.push((metadata.modified()?, metadata.len(), path));
            }
        }
    }
    removable.sort();
    for (_, size, path) in removable {
        if held <= limit {
            break;
        }
        fs::remove_file(&path)?;
        held = held.saturating_sub(size);
    }
    Ok(())
}

/// The caller's heartbeat, sent as often as it asks while files are copied: copying and
/// trimming gigabytes can outlast a lease.
struct Beat<'a, 'b> {
    tick: &'a mut Tick<'b>,
    last: Instant,
}

impl<'a, 'b> Beat<'a, 'b> {
    fn new(tick: &'a mut Tick<'b>) -> Self {
        Self {
            tick,
            last: Instant::now(),
        }
    }

    /// Send it when it is due. An error is the caller saying to stop.
    fn send(&mut self) -> io::Result<()> {
        if self.last.elapsed() >= self.tick.every {
            self.last = Instant::now();
            if (self.tick.call)() == Go::Stop {
                return Err(io::Error::other(
                    "the run was stopped while the caches were copied",
                ));
            }
        }
        Ok(())
    }
}

/// Take the shared caches' lock, calling the tick while waiting, for no longer than `wait`.
fn hold(
    shared: &Path,
    how: FlockOperation,
    wait: Duration,
    tick: &mut Tick<'_>,
) -> Result<File, String> {
    fs::create_dir_all(shared).map_err(|e| format!("could not make {}: {e}", shared.display()))?;
    let path = shared.join("lock");
    let file = crate::lockfile::open(&path)?;
    let began = Instant::now();
    let mut beaten = Instant::now();
    loop {
        match flock(&file, how) {
            Ok(()) => return Ok(file),
            Err(Errno::WOULDBLOCK) => {}
            Err(e) => return Err(format!("could not lock {}: {e}", path.display())),
        }
        if began.elapsed() >= wait {
            return Err(format!(
                "another run held them for more than {} seconds",
                wait.as_secs()
            ));
        }
        if beaten.elapsed() >= tick.every {
            beaten = Instant::now();
            if (tick.call)() == Go::Stop {
                return Err("the run was stopped while it waited".to_owned());
            }
        }
        std::thread::sleep(LOOK);
    }
}

/// Copy the files and links under `from` to `to`, leaving alone a file that is already the
/// same size and no older. With `whole`, each is written aside and moved into place, so that
/// a reader never sees part of one. A file system that can share a file's blocks between two
/// names does so, which makes this cheap.
fn copy(from: &Path, to: &Path, whole: bool, beat: &mut Beat<'_, '_>) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let (source, target) = (entry.path(), to.join(entry.file_name()));
        if source.ends_with(NOT_SHARED) {
            continue;
        }
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy(&source, &target, whole, beat)?;
        } else if kind.is_symlink() {
            if fs::symlink_metadata(&target).is_err() {
                std::os::unix::fs::symlink(fs::read_link(&source)?, &target)?;
            }
        } else if kind.is_file() && !same(&source, &target) {
            beat.send()?;
            if whole {
                add_whole(&source, &target, beat)?;
            } else {
                copy_beating(&source, &target, beat)?;
            }
        }
    }
    Ok(())
}

/// Put a file in the shared caches whole: copied beside its place and moved into it, and
/// nothing left beside it when that fails.
fn add_whole(source: &Path, target: &Path, beat: &mut Beat<'_, '_>) -> io::Result<()> {
    let mut aside = target.to_owned().into_os_string();
    aside.push(".publishing");
    let aside = PathBuf::from(aside);
    let added = copy_beating(source, &aside, beat)
        // When it was added here is what says which to remove first. It is opened to be read,
        // which a file its owner may not write to allows.
        .and_then(|()| File::open(&aside)?.set_modified(SystemTime::now()))
        .and_then(|()| fs::rename(&aside, target));
    if added.is_err() {
        // One that was never made is not there to be removed.
        let _ = fs::remove_file(&aside);
    }
    added
}

/// How much of a file is copied between two heartbeats are due to be looked at.
const CHUNK: usize = 1 << 20;

/// `fs::copy`, but in pieces, so a single file that takes longer than a lease to copy still sends
/// the caller's heartbeat, and stops when the caller says to. The file's permissions come with it.
fn copy_beating(source: &Path, target: &Path, beat: &mut Beat<'_, '_>) -> io::Result<()> {
    use std::io::{Read as _, Write as _};
    let mut from = File::open(source)?;
    let mut to = File::create(target)?;
    let mut piece = vec![0_u8; CHUNK];
    loop {
        let read = from.read(&mut piece)?;
        if read == 0 {
            break;
        }
        to.write_all(&piece[..read])?;
        beat.send()?;
    }
    to.set_permissions(from.metadata()?.permissions())?;
    Ok(())
}

fn same(source: &Path, target: &Path) -> bool {
    let (Ok(source), Ok(target)) = (fs::metadata(source), fs::metadata(target)) else {
        return false;
    };
    source.len() == target.len()
        && matches!((source.modified(), target.modified()), (Ok(a), Ok(b)) if b >= a)
}
