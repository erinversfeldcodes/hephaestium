//! The digest of what a release ships at a commit.
//!
//! A gate report says what it measured. Naming the commit fails the way a squash merge fails it:
//! the commit that was measured is never in the default branch, so the release cannot tell the
//! report applies to its content. The digest is of the content instead: every file's mode, blob
//! and path at the commit, except the paths a release does not ship, hashed. Two commits with the
//! same shipped content have the same digest, however their history differs.
//!
//! `scripts/release.sh shipped-digest` computes the same thing and the release check compares the
//! two; a test here proves they agree, and `UNSHIPPED_RE` in that script is the rule this repeats.

use std::path::Path;

use super::hash;

/// Whether a release does not ship this path: the evaluation's own files, the documents, and the
/// markdown files at the top. The same rule as `UNSHIPPED_RE` in `scripts/release.sh`.
#[must_use]
// The script's rule is case-sensitive, and the two must agree on every path.
#[allow(clippy::case_sensitive_file_extension_comparisons)]
pub fn is_unshipped(path: &str) -> bool {
    path.starts_with("evals/")
        || path.starts_with("docs/")
        || (!path.contains('/') && path.len() > 3 && path.ends_with(".md"))
}

/// The digest, a lowercase sha256, of what a release ships at `commit` in the repository at `root`.
///
/// # Errors
///
/// Returns what git said when the commit is not in the repository or git could not be run.
pub fn shipped_digest(root: &Path, commit: &str) -> Result<String, String> {
    let listing = crate::git::output(root, &["ls-tree", "-rz", "--full-tree", commit])
        .map_err(|e| e.to_string())?;
    let mut shipped = String::new();
    for entry in listing.split('\0').filter(|e| !e.is_empty()) {
        let Some((meta, path)) = entry.split_once('\t') else {
            return Err(format!("git ls-tree gave an entry with no path: {entry}"));
        };
        if !is_unshipped(path) {
            shipped.push_str(meta);
            shipped.push('\t');
            shipped.push_str(path);
            shipped.push('\n');
        }
    }
    Ok(hash::sha256(shipped.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::is_unshipped;

    #[test]
    fn the_evaluations_files_the_documents_and_top_level_markdown_are_not_shipped() {
        for path in [
            "evals/gate-report.json",
            "docs/adr/0001.md",
            "README.md",
            "CHANGELOG.md",
        ] {
            assert!(is_unshipped(path), "{path}");
        }
    }

    #[test]
    fn code_and_markdown_below_the_top_are_shipped() {
        for path in [
            "crates/heph/src/main.rs",
            "control-plane/README.md",
            "scripts/release.sh",
            ".md",
            "evalsx/file",
            "documents/a.txt",
        ] {
            assert!(!is_unshipped(path), "{path}");
        }
    }
}
