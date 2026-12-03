//! Where a run is kept: `<runs>/<repository>/<ticket>-<workload id>`. Everything that makes
//! such a path or reads one does it here.

use std::path::{Path, PathBuf};

/// The directory of a run under `runs`. `repository` is the one name it is kept under.
#[must_use]
pub fn run_directory(runs: &Path, repository: &str, ticket: &str, id: &str) -> PathBuf {
    runs.join(repository).join(format!("{ticket}-{id}"))
}

/// A file kept beside a run's workspace and named for it: `<workspace>.<extension>`.
#[must_use]
pub fn beside(workspace: &Path, extension: &str) -> PathBuf {
    let name = workspace
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    workspace.with_file_name(format!("{name}.{extension}"))
}

/// The runs directory a run's directory is in.
#[must_use]
pub fn runs_above(run: &Path) -> Option<&Path> {
    run.parent().and_then(Path::parent)
}

/// The workload a run's directory keeps, as the document it was written as, or nothing where it
/// is not there or cannot be read.
#[must_use]
pub fn stored_workload(directory: &Path) -> Option<serde_json::Value> {
    let text = std::fs::read_to_string(directory.join("workload.json")).ok()?;
    serde_json::from_str(&text).ok()
}

/// The ticket and the workload id a run's directory is named for.
#[must_use]
pub fn parts(name: &str) -> Option<(&str, &str)> {
    name.split_once('-')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_beside_a_workspace_is_named_for_it() {
        assert_eq!(
            beside(Path::new("/r/work/abc"), "proofs.json"),
            Path::new("/r/work/abc.proofs.json")
        );
    }

    #[test]
    fn a_runs_directory_is_read_back_as_it_was_made() {
        let made = run_directory(Path::new("/r"), "o-n", "12", "ab-cd");

        assert_eq!(runs_above(&made), Some(Path::new("/r")));
        let name = made.file_name().and_then(|n| n.to_str()).expect("a name");
        assert_eq!(parts(name), Some(("12", "ab-cd")));
    }
}
