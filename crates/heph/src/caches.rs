//! The package caches that the runs of a machine share, so that what one fetched the next does
//! not fetch again.
//!
//! No tool ever works in the shared caches. A run works in caches of its own, which are filled
//! from the shared ones before its bootstrap steps and publish what those steps added after
//! they succeeded. So every step of a run, whatever it does to a cache, is safe beside other
//! runs, and nothing the agent writes afterwards reaches another run.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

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
    for cache in CACHES {
        let from = shared.join(cache);
        if from.is_dir() {
            copy(&from, &home.join(cache), false)
                .map_err(|e| format!("could not copy {}: {e}", from.display()))?;
        }
    }
    Ok(())
}

/// Publish what the caches under `home` hold that the shared ones lack or hold differently.
/// Each file appears whole or not at all.
///
/// # Errors
///
/// Returns why nothing, or not everything, was published.
pub fn publish(
    home: &Path,
    shared: &Path,
    wait: Duration,
    tick: &mut Tick<'_>,
) -> Result<(), String> {
    let _held = hold(shared, FlockOperation::NonBlockingLockExclusive, wait, tick)?;
    for cache in CACHES {
        let from = home.join(cache);
        if from.is_dir() {
            copy(&from, &shared.join(cache), true)
                .map_err(|e| format!("could not publish {}: {e}", from.display()))?;
        }
    }
    Ok(())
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
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(|e| format!("could not open {}: {e}", path.display()))?;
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
fn copy(from: &Path, to: &Path, whole: bool) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let (source, target) = (entry.path(), to.join(entry.file_name()));
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy(&source, &target, whole)?;
        } else if kind.is_symlink() {
            if fs::symlink_metadata(&target).is_err() {
                std::os::unix::fs::symlink(fs::read_link(&source)?, &target)?;
            }
        } else if kind.is_file() && !same(&source, &target) {
            if whole {
                let mut aside = target.clone().into_os_string();
                aside.push(".publishing");
                let aside = PathBuf::from(aside);
                fs::copy(&source, &aside)?;
                fs::rename(&aside, &target)?;
            } else {
                fs::copy(&source, &target)?;
            }
        }
    }
    Ok(())
}

fn same(source: &Path, target: &Path) -> bool {
    let (Ok(source), Ok(target)) = (fs::metadata(source), fs::metadata(target)) else {
        return false;
    };
    source.len() == target.len()
        && matches!((source.modified(), target.modified()), (Ok(a), Ok(b)) if b >= a)
}
