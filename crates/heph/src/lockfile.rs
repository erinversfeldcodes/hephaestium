//! The file a lock is taken on: made when it is not there, and never emptied, since what
//! holds it does not read it.

use std::fs::{File, OpenOptions};
use std::path::Path;

/// Open the lock file at `path`.
///
/// # Errors
///
/// Returns why it could not be made or opened, naming it.
pub fn open(path: &Path) -> Result<File, String> {
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .map_err(|e| format!("could not open {}: {e}", path.display()))
}
