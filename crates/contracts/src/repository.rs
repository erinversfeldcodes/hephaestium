//! A GitHub repository, as `owner/name`.

use std::fmt;
use std::str::FromStr;

/// One repository: an owner and a name, which GitHub spells the way `cases/repository/` lists.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Repository {
    owner: String,
    name: String,
}

/// Text that is not a repository as `owner/name`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotARepository(String);

impl fmt::Display for NotARepository {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?} is not a repository as OWNER/NAME", self.0)
    }
}

impl std::error::Error for NotARepository {}

impl Repository {
    /// The account that owns the repository.
    #[must_use]
    pub fn owner(&self) -> &str {
        &self.owner
    }

    /// The repository's own name, without its owner.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }
}

impl fmt::Display for Repository {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.owner, self.name)
    }
}

impl FromStr for Repository {
    type Err = NotARepository;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match text.split_once('/') {
            Some((owner, name)) if is_owner(owner) && is_name(name) => Ok(Self {
                owner: owner.to_owned(),
                name: name.to_owned(),
            }),
            _ => Err(NotARepository(text.to_owned())),
        }
    }
}

/// Letters, digits and single hyphens, none at either end, 39 at most.
fn is_owner(owner: &str) -> bool {
    owner.len() <= 39
        && !owner.is_empty()
        && !owner.starts_with('-')
        && !owner.ends_with('-')
        && !owner.contains("--")
        && owner
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

/// Letters, digits, `-`, `_` and `.`, 100 at most; not `.` or `..`, and not ending in `.git`.
fn is_name(name: &str) -> bool {
    name.len() <= 100
        && !matches!(name, "" | "." | "..")
        && !name.to_ascii_lowercase().ends_with(".git")
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::Path;

    /// The lines of a shared case file: comments and empty lines are skipped, the rest are read
    /// exactly as they stand.
    fn cases(file: &str) -> Vec<String> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../cases/repository")
            .join(file);
        let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let lines: Vec<String> = text
            .split('\n')
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .map(str::to_owned)
            .collect();
        assert!(
            lines.len() > 10,
            "{file} lists too few cases to be the shared set"
        );
        lines
    }

    #[test]
    fn every_accepted_string_is_a_repository_that_reads_back_as_it_was_written() {
        for text in cases("accepted.txt") {
            let repository: Repository = text.parse().unwrap_or_else(|e| panic!("{e}"));
            assert_eq!(repository.to_string(), text);
            assert_eq!(
                format!("{}/{}", repository.owner(), repository.name()),
                text
            );
        }
    }

    #[test]
    fn every_rejected_string_is_refused_and_named_in_the_error() {
        for text in cases("rejected.txt").into_iter().chain([String::new()]) {
            let error = text.parse::<Repository>().expect_err(&format!("{text:?}"));
            assert!(error.to_string().contains("OWNER/NAME"), "{error}");
        }
    }
}
