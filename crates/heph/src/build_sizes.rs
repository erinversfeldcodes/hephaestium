//! What the worker's runs have taken from the disk, kept so that a claim is made only where the
//! next run will fit.
//!
//! When a run's workspace or build output is removed, the bytes it freed are recorded here under
//! the repository the run was for. The record is a small file in the runs directory, so that a
//! restarted worker remembers, and holds the last [`KEPT`] sizes, so that one unusual run does not
//! decide the answer for ever.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// How many removals are remembered, all repositories together.
pub const KEPT: usize = 50;

/// The name of the file in the runs directory.
const FILE: &str = ".build-sizes.json";

/// Held while the file is read and written, so that the slots of one worker do not lose each
/// other's sizes.
static WRITING: Mutex<()> = Mutex::new(());

/// The sizes kept in one runs directory.
pub struct BuildSizes {
    file: PathBuf,
}

impl BuildSizes {
    /// The record kept in `runs`.
    #[must_use]
    pub fn in_runs(runs: &Path) -> Self {
        Self {
            file: runs.join(FILE),
        }
    }

    /// Remember that a run of `repository` used `bytes`. A size of nothing is not kept. A record
    /// that cannot be written is not worth stopping for: the next claim is decided on what was
    /// kept before.
    pub fn record(&self, repository: &str, bytes: u64) {
        if bytes == 0 {
            return;
        }
        let _writing = WRITING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut entries = self.read();
        entries.push((repository.to_owned(), bytes));
        let drop = entries.len().saturating_sub(KEPT);
        entries.drain(..drop);
        let rows: Vec<serde_json::Value> = entries
            .iter()
            .map(|(repository, bytes)| serde_json::json!({ "repository": repository, "bytes": bytes }))
            .collect();
        let temporary = self.file.with_extension("json.new");
        if std::fs::write(&temporary, serde_json::Value::Array(rows).to_string()).is_ok() {
            let _ = std::fs::rename(&temporary, &self.file);
        }
    }

    /// The largest size kept for `repository`, or for all of them when none is named. Nothing
    /// kept, or a record that cannot be read, is 0.
    #[must_use]
    pub fn largest(&self, repository: Option<&str>) -> u64 {
        self.read()
            .iter()
            .filter(|(kept, _)| repository.is_none_or(|wanted| wanted == kept))
            .map(|(_, bytes)| *bytes)
            .max()
            .unwrap_or(0)
    }

    fn read(&self) -> Vec<(String, u64)> {
        let Ok(text) = std::fs::read_to_string(&self.file) else {
            return Vec::new();
        };
        let Ok(serde_json::Value::Array(rows)) = serde_json::from_str(&text) else {
            return Vec::new();
        };
        rows.iter()
            .filter_map(|row| {
                Some((
                    row["repository"].as_str()?.to_owned(),
                    row["bytes"].as_u64()?,
                ))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("heph-build-sizes-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("scratch");
        path
    }

    #[test]
    fn nothing_recorded_is_zero() {
        let runs = scratch("none");
        assert_eq!(BuildSizes::in_runs(&runs).largest(None), 0);
        assert_eq!(BuildSizes::in_runs(&runs).largest(Some("o-r")), 0);
    }

    #[test]
    fn the_largest_is_kept_per_repository_and_over_all() {
        let runs = scratch("largest");
        let sizes = BuildSizes::in_runs(&runs);
        sizes.record("o-small", 1_000);
        sizes.record("o-big", 20_000);
        sizes.record("o-big", 5_000);
        assert_eq!(sizes.largest(Some("o-small")), 1_000);
        assert_eq!(sizes.largest(Some("o-big")), 20_000);
        assert_eq!(sizes.largest(Some("o-unseen")), 0);
        assert_eq!(sizes.largest(None), 20_000);
    }

    #[test]
    fn a_size_of_nothing_is_not_kept() {
        let runs = scratch("zero");
        let sizes = BuildSizes::in_runs(&runs);
        sizes.record("o-r", 0);
        assert!(!runs.join(FILE).exists());
    }

    #[test]
    fn what_was_recorded_is_there_when_the_worker_starts_again() {
        let runs = scratch("restart");
        BuildSizes::in_runs(&runs).record("o-r", 20_600_000_000);
        let after_restart = BuildSizes::in_runs(&runs);
        assert_eq!(after_restart.largest(Some("o-r")), 20_600_000_000);
    }

    #[test]
    fn only_the_most_recent_removals_are_kept_so_an_old_giant_is_forgotten() {
        let runs = scratch("bounded");
        let sizes = BuildSizes::in_runs(&runs);
        sizes.record("o-r", 99_000);
        for _ in 0..KEPT {
            sizes.record("o-r", 10);
        }
        assert_eq!(sizes.largest(None), 10);
        let rows = std::fs::read_to_string(runs.join(FILE)).expect("file");
        let rows: Vec<serde_json::Value> = serde_json::from_str(&rows).expect("json");
        assert_eq!(rows.len(), KEPT);
    }

    #[test]
    fn a_record_that_cannot_be_read_is_taken_as_nothing_and_replaced_by_the_next() {
        let runs = scratch("corrupt");
        std::fs::write(runs.join(FILE), "not json").expect("write");
        let sizes = BuildSizes::in_runs(&runs);
        assert_eq!(sizes.largest(None), 0);
        sizes.record("o-r", 7);
        assert_eq!(sizes.largest(None), 7);
    }
}
